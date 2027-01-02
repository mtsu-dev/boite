//! What listens on this machine. A model takes up to four gigabytes, so it is in a process of its own, there is one at
//! a time, and it goes once nobody has spoken for a while.

use super::{
    catalogue::{Runtime, entry},
    ear::{self, Desk, Line},
    language,
    models::Shelf,
    shelf, sound, whisper, whistle,
};
use crate::{
    App,
    error::{Result, refuse},
};
use api::speech::{Backend, Config, Heard, TranscribeParams};
use host::{
    Child, Host, Output, locate,
    speech::{Voice, What},
    task::Task,
};
use std::{
    env::consts::{ARCH, OS},
    path::{Path, PathBuf},
    pin::pin,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
    thread::available_parallelism,
    time::Duration,
};
use tokio::{
    sync::{Mutex, Notify, oneshot, watch},
    time::{sleep, timeout},
};

/// How long it stays with nothing to do: longer than the two minutes of silence that a dictation goes on through.
const IDLE: Duration = Duration::from_secs(150);
/// How long it may read its model.
const LOADING: Duration = Duration::from_secs(120);
/// The most that a program answers.
pub const LARGEST: usize = 512 << 10;

/// What a choice leads to.
#[derive(Clone, Debug, PartialEq)]
pub enum Program {
    /// `whisper-server`, which keeps its model.
    Server { path: PathBuf, model: PathBuf },
    /// `whisper-cli`, which reads it again for each recording.
    Cli { path: PathBuf, model: PathBuf },
    /// `boite speech`, with the folder of a library, empty where it needs none, and that of a model.
    Ear { voice: Voice, library: PathBuf, model: PathBuf },
    /// Whistle's own.
    Needle { path: PathBuf, model: PathBuf },
}

/// What runs the model a choice names. `None` for whisper.cpp.
pub fn backend(config: &Config) -> Option<Backend> {
    if config.model_path.is_empty() { entry(&config.model)?.backend } else { None }
}

impl Program {
    /// `None` unless it is all there.
    pub fn of(shelf: &Shelf, config: &Config) -> Option<Self> {
        let Some(backend) = backend(config) else { return Self::whisper(shelf, config) };
        if !shelf.runs(Some(backend)) || !shelf.has(&config.model) {
            return None;
        }
        let runtime = Runtime::of(Some(backend), OS, ARCH);
        let folder = runtime.as_ref().map(|runtime| shelf.runtime(runtime)).unwrap_or_default();
        let model = shelf.files(&config.model).swap_remove(0);
        let voice = match backend {
            Backend::Whistle => return Some(Self::Needle { path: folder.join(runtime?.files().next()?), model }),
            Backend::Nemotron => Voice::Nemotron,
            Backend::Parakeet => Voice::Parakeet,
            Backend::Cohere => Voice::Cohere,
            Backend::Tinyasr => Voice::Tinyasr,
        };
        Some(Self::Ear { voice, library: folder, model: model.parent()?.into() })
    }

    fn whisper(shelf: &Shelf, config: &Config) -> Option<Self> {
        let named = |path: &str| Some(PathBuf::from(path)).filter(|path| path.is_file());
        let model = match &*config.model_path {
            "" => shelf.files(&config.model).into_iter().next().filter(|model| model.is_file())?,
            path => named(path)?,
        };
        let ours = || Some(shelf.runtime(&Runtime::of(None, OS, ARCH)?).join("whisper-cli.exe"));
        let path = match &*config.executable {
            "" => ours()
                .filter(|path| path.is_file())
                .or_else(|| locate("whisper-server").or_else(|| locate("whisper-cli")))?,
            path => named(path)?,
        };
        let name = path.file_name()?.to_string_lossy().into_owned();
        // They are built together, and the server answers sooner.
        let server = path.with_file_name(name.replace("whisper-cli", "whisper-server"));
        let stays = name.contains("server") || server != path && server.is_file();
        Some(if stays { Self::Server { path: server, model } } else { Self::Cli { path, model } })
    }

    fn stays(&self) -> bool {
        matches!(self, Self::Server { .. } | Self::Ear { .. })
    }
}

/// The one that runs, if one does. Whoever holds the lock may start it.
#[derive(Default)]
pub struct Slot {
    running: Mutex<Option<Running>>,
    /// Rung when the one that reads its model is not wanted any more.
    unwanted: Notify,
    /// How often that was. Whoever waited for the lock meanwhile wants the one before too.
    ends: AtomicUsize,
}

struct Running {
    program: Program,
    way: Way,
    uses: watch::Sender<usize>,
    /// It ends when this goes.
    stays: oneshot::Sender<()>,
    follows: Task<()>,
}

/// How it is asked.
#[derive(Clone)]
pub enum Way {
    /// The address of a server.
    Page(String),
    Line(Line),
}

/// Somebody waits for its answer.
pub struct Use {
    pub way: Way,
    uses: watch::Sender<usize>,
}

impl Drop for Use {
    fn drop(&mut self) {
        self.uses.send_modify(|uses| *uses -= 1);
    }
}

impl Slot {
    /// Starts it ahead of the first request, if there is one to start.
    pub async fn warm(&'static self, app: &'static App, config: &Config) {
        if let Some(program) = Program::of(&shelf(app), config).filter(Program::stays) {
            let _ = self.take(app, program).await;
        }
    }

    /// Ends it, and waits until it is gone: its files can be removed then.
    pub async fn end(&self) {
        self.ends.fetch_add(1, Relaxed);
        self.unwanted.notify_waiters();
        if let Some(running) = self.running.lock().await.take() {
            running.end().await;
        }
    }

    pub async fn hear(
        &'static self,
        app: &'static App,
        config: &Config,
        asked: &TranscribeParams,
        sound: &[u8],
    ) -> Result<Heard> {
        let Some(program) = Program::of(&shelf(app), config) else {
            refuse!(
                { "says": "speech-gone" },
                "The model is gone, or the program that runs it. See the Voice settings."
            );
        };
        let samples = sound::samples(sound);
        let chosen = &*config.language;
        let language = match &program {
            Program::Cli { path, model } => return whisper::once(app, path, model, config, asked, sound).await,
            Program::Needle { path, model } => {
                return whistle::hear(app, path, model, chosen, asked.language.as_deref(), samples).await;
            }
            Program::Ear { voice: Voice::Cohere, .. } => language::for_cohere(chosen, asked.app_language.as_deref())?,
            Program::Ear { voice: Voice::Tinyasr, .. } => {
                language::check_for(Some(Backend::Tinyasr), chosen)?;
                chosen
            }
            // It finds the language itself, and takes none.
            Program::Ear { voice: Voice::Parakeet, .. } => "",
            Program::Ear { .. } | Program::Server { .. } => chosen,
        };
        // It goes on reading its model when this dictation is given up: the next one wants it too.
        let using = host::task::spawn(self.take(app, program)).await??;
        match &using.way {
            Way::Page(address) => whisper::ask(address, config, asked, sound).await,
            Way::Line(line) => {
                let text = line.ask(What::Hear { language: language.into() }, samples).await?;
                Ok(Heard { text, language: None })
            }
        }
    }

    /// The one of a program, ready to be asked.
    pub async fn take(&'static self, app: &'static App, program: Program) -> Result<Use> {
        let ends = self.ends.load(Relaxed);
        let mut running = self.running.lock().await;
        if self.ends.load(Relaxed) != ends {
            refuse!({ "says": "speech-changed" }, "The voice model changed meanwhile. Say it again.");
        }
        let is_it = |running: &Running| running.program == program && !running.uses.is_closed();
        if !running.as_ref().is_some_and(is_it) {
            // Two models at once may be more than the machine holds.
            if let Some(before) = running.take() {
                before.end().await;
            }
            *running = Some(self.start(app, program).await?);
        }
        let Running { way, uses, .. } = running.as_ref().expect("it is there now");
        uses.send_modify(|uses| *uses += 1);
        Ok(Use { way: way.clone(), uses: uses.clone() })
    }

    async fn start(&self, app: &'static App, program: Program) -> Result<Running> {
        let mut unwanted = pin!(self.unwanted.notified());
        unwanted.as_mut().enable();
        let mut starts = 3;
        let (child, way, desk) = loop {
            let (line, desk) = ear::line();
            let (spec, way, name) = match &program {
                Program::Server { path, model } => {
                    let (spec, address) = whisper::spec(app, path, model)?;
                    (spec, Way::Page(address), format!("whisper-server could not load {}", name(model)))
                }
                Program::Ear { voice, library, model } => {
                    let spec = ear::spec(app, *voice, library, model, threads().min(4));
                    (spec, Way::Line(line), format!("Dictation could not load {}", name(model)))
                }
                Program::Cli { .. } | Program::Needle { .. } => refuse!("This model is read for each recording."),
            };
            let mut child = app.host.spawn(Host::new_child()?, spec);
            let load = async {
                if let Way::Page(address) = &way {
                    whisper::load(&mut child, address).await
                } else {
                    ear::load(&mut child).await
                }
            };
            let (ready, runs) = tokio::select! {
                ready = timeout(LOADING, load) => match ready {
                    Ok(ready) => (ready, false),
                    Err(_) => (Err("it took too long".into()), true),
                },
                () = unwanted.as_mut() => (Err("the voice model changed".into()), true),
            };
            let Err(why) = ready else { break (child, way, desk) };
            // One that ended by itself has nothing more to say, and nobody may wait for it.
            if runs {
                end(child).await;
            } else {
                child.forget();
            }
            starts -= 1;
            // Another program can take the port of a server while it reads its model: it gets another one.
            if starts == 0 || !why.contains("bind to server socket") {
                refuse!("{name}: {why}.");
            }
        };
        let ((uses, used), (stays, leaves)) = (watch::channel(0), oneshot::channel());
        Ok(Running { program, way, uses, stays, follows: host::task::spawn(follow(child, used, leaves, desk)) })
    }
}

impl Running {
    async fn end(self) {
        drop(self.stays);
        let _ = self.follows.await;
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into()
}

/// Half of the processors, for a person works beside it, and eight are as fast as more.
pub fn threads() -> usize {
    let all = available_parallelism().map_or(1, usize::from);
    (all / 2).min(8).max(all.min(4))
}

/// Carries what is asked and answered, and reads all else that it says, for it would stop at a full pipe. Until it has
/// to leave, it failed, or nobody had a use for it for a while.
async fn follow(mut child: Child, mut uses: watch::Receiver<usize>, mut leaves: oneshot::Receiver<()>, mut desk: Desk) {
    loop {
        let rests = *uses.borrow_and_update() == 0;
        tokio::select! {
            output = child.next() => match output {
                Output::Wrote { at, bytes, .. } => {
                    child.ack(at + bytes.len() as u64);
                    if !desk.heard(&bytes) {
                        break;
                    }
                }
                Output::Exited(_) | Output::Lost(_) => return child.forget(),
                Output::Started { .. } | Output::Errors(_) => {}
            },
            Some(asked) = desk.next() => child.write(asked),
            Ok(()) = uses.changed() => {}
            _ = &mut leaves => break,
            () = sleep(IDLE), if rests => break,
        }
    }
    // Whoever comes from here on starts another, and whoever still asks is told that it ended.
    drop((uses, desk));
    end(child).await;
}

async fn end(mut child: Child) {
    child.kill(Duration::ZERO);
    while !matches!(child.next().await, Output::Exited(_) | Output::Lost(_)) {}
    child.forget();
}
