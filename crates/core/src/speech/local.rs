//! The program of this machine that listens: `whisper-server`, which keeps its model and stays for a while, or
//! `whisper-cli`, which reads the model again for each recording. Neither gets a file: the sound goes to them in memory.

use super::sound::{form, length};
use crate::{
    App,
    error::{Error, Result, refuse},
    web,
};
use anyhow::anyhow;
use api::speech::{Config, Heard, TranscribeParams};
use host::{Captured, Child, Host, Output, Spec, capture, locate};
use hyper::{Request, StatusCode, header::CONTENT_TYPE};
use serde::Deserialize;
use std::{
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    pin::pin,
    thread::available_parallelism,
    time::Duration,
};
use tokio::{
    net::TcpStream,
    process::Command,
    sync::{Mutex, Notify, watch},
    time::{sleep, timeout},
};

/// How long it stays with nothing to do: longer than the longest dictation, which asks it for previews.
const IDLE: Duration = Duration::from_secs(150);
/// How long it may read its model.
const LOADING: Duration = Duration::from_secs(120);
const LARGEST: usize = 512 << 10;

#[derive(Clone, PartialEq)]
struct Program {
    path: PathBuf,
    model: PathBuf,
    /// It is a server.
    stays: bool,
}

/// The server that runs, if one does. Whoever holds the lock may start it.
#[derive(Default)]
pub struct Slot {
    running: Mutex<Option<Server>>,
    /// Rung when the one that reads its model is not wanted any more.
    unwanted: Notify,
}

/// It ends once nobody holds `uses` any more.
struct Server {
    program: Program,
    address: String,
    uses: watch::Sender<usize>,
}

/// Somebody waits for its answer.
struct Use {
    address: String,
    uses: watch::Sender<usize>,
}

impl Drop for Use {
    fn drop(&mut self) {
        self.uses.send_modify(|uses| *uses -= 1);
    }
}

/// How a recording is listened to.
struct Manner {
    language: String,
    /// How much of its half minute the model looks at, in fiftieths of a second. All of it without.
    context: Option<usize>,
}

impl Program {
    /// What a choice leads to, if it is all there.
    fn of(config: &Config) -> Option<Self> {
        let model = Some(PathBuf::from(&config.model_path)).filter(|model| model.is_file())?;
        let path = match &*config.executable {
            "" => locate("whisper-server").or_else(|| locate("whisper-cli"))?,
            named => Some(PathBuf::from(named)).filter(|path| path.is_file())?,
        };
        let name = path.file_name()?.to_string_lossy().into_owned();
        // They are built together, and the server answers sooner.
        let server = path.with_file_name(name.replace("whisper-cli", "whisper-server"));
        let stays = name.contains("server") || server != path && server.is_file();
        Some(Self { path: if stays { server } else { path }, model, stays })
    }
}

pub fn is_ready(config: &Config) -> bool {
    Program::of(config).is_some()
}

impl Slot {
    /// Starts the server ahead of the first request, if there is one to start.
    pub async fn warm(&'static self, app: &'static App, config: &Config) {
        if let Some(program) = Program::of(config).filter(|program| program.stays) {
            let _ = self.take(app, program).await;
        }
    }

    pub async fn end(&self) {
        self.unwanted.notify_waiters();
        self.running.lock().await.take();
    }

    pub async fn hear(
        &'static self,
        app: &'static App,
        config: &Config,
        asked: &TranscribeParams,
        sound: &[u8],
    ) -> Result<Heard> {
        let Some(program) = Program::of(config) else {
            refuse!("The program that listens is gone, or its model. See the Voice settings.");
        };
        let known = Some(&config.language).filter(|language| !language.is_empty()).or(asked.language.as_ref());
        let manner = Manner {
            language: known.map_or("auto", |language| language).into(),
            // Twice as fast for a little less care, which a preview can afford.
            context: asked.preview.then(|| (length(sound) + 64).min(1500)),
        };
        if !program.stays {
            return once(app, &program, &manner, sound).await;
        }
        // It goes on reading its model when this dictation is given up: the next one wants it too.
        let using = tokio::spawn(self.take(app, program)).await??;
        ask(&using.address, &manner, sound).await
    }

    /// The server of a program, ready to be asked.
    async fn take(&'static self, app: &'static App, program: Program) -> Result<Use> {
        let mut running = self.running.lock().await;
        let is_it = |server: &Server| server.program == program && !server.uses.is_closed();
        if !running.as_ref().is_some_and(is_it) {
            // Two models at once may be more than the machine holds.
            running.take();
            *running = Some(self.start(app, program).await?);
        }
        let Server { address, uses, .. } = running.as_ref().expect("it is there now");
        uses.send_modify(|uses| *uses += 1);
        Ok(Use { address: address.clone(), uses: uses.clone() })
    }

    async fn start(&self, app: &'static App, program: Program) -> Result<Server> {
        let mut unwanted = pin!(self.unwanted.notified());
        unwanted.as_mut().enable();
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        // It answers every page of a browser, and one of its words changes the model: no page knows this name.
        let letters: [u8; 24] = api::random("");
        let path = format!("/{}", String::from_utf8_lossy(&letters));
        let (listens, model) = (port.to_string(), program.model.to_string_lossy());
        let threads = threads();
        let args = ["-m", &model, "-t", &threads, "-ng", "-nt", "--host", "127.0.0.1", "--port", &listens];
        let spec = Spec {
            program: program.path.to_string_lossy().into(),
            args: args.into_iter().chain(["--request-path", &path]).map(Into::into).collect(),
            cwd: app.dir.to_string_lossy().into(),
            ..Spec::default()
        };
        let mut child = app.host.spawn(Host::new_child()?, spec);
        let (ready, runs) = tokio::select! {
            ready = timeout(LOADING, load(&mut child, port)) => match ready {
                Ok(ready) => (ready, false),
                Err(_) => (Err("it took too long".into()), true),
            },
            () = unwanted => (Err("the Voice settings changed".into()), true),
        };
        if let Err(why) = ready {
            // One that ended by itself has nothing more to say, and nobody may wait for it.
            if runs {
                end(child).await
            } else {
                child.forget()
            }
            refuse!("{} did not start with {}: {why}.", name(&program.path), name(&program.model));
        }
        let (uses, used) = watch::channel(0);
        tokio::spawn(follow(child, used));
        Ok(Server { program, address: format!("http://127.0.0.1:{port}{path}"), uses })
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into()
}

/// Half of the processors, for a person works beside it, and eight are as fast as more.
fn threads() -> String {
    let all = available_parallelism().map_or(1, usize::from);
    (all / 2).min(8).max(all.min(4)).to_string()
}

/// Waits until a server has read its model, or says why it ended before.
async fn load(child: &mut Child, port: u16) -> Result<(), String> {
    let mut complaint = String::new();
    loop {
        tokio::select! {
            output = child.next() => match output {
                Output::Started { .. } => {}
                Output::Wrote { at, bytes, .. } => child.ack(at + bytes.len() as u64),
                Output::Errors(bytes) => {
                    let text = String::from_utf8_lossy(&bytes).to_lowercase();
                    let is_one = |line: &&str| ["error", "failed", "couldn't"].iter().any(|word| line.contains(word));
                    if let Some(line) = text.lines().rfind(is_one) {
                        complaint = line.trim().trim_end_matches('.').chars().take(300).collect();
                    }
                }
                Output::Exited(_) if complaint.is_empty() => return Err("it ended at once".into()),
                Output::Exited(_) => return Err(complaint),
                Output::Lost(error) => return Err(error),
            },
            // It opens its port once it is ready. It says so too, but its words stay in a buffer of its own.
            () = sleep(Duration::from_millis(50)) => {
                if TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await.is_ok() {
                    return Ok(());
                }
            }
        }
    }
}

/// Reads what a server says, for it would stop at a full pipe, until nobody has a use for it.
async fn follow(mut child: Child, mut uses: watch::Receiver<usize>) {
    loop {
        let rests = *uses.borrow_and_update() == 0;
        tokio::select! {
            output = child.next() => match output {
                Output::Wrote { at, bytes, .. } => child.ack(at + bytes.len() as u64),
                Output::Exited(_) | Output::Lost(_) => return child.forget(),
                Output::Started { .. } | Output::Errors(_) => {}
            },
            changed = uses.changed() => if changed.is_err() { break },
            () = sleep(IDLE), if rests => break,
        }
    }
    // Whoever comes from here on starts another.
    drop(uses);
    end(child).await;
}

async fn end(mut child: Child) {
    child.kill(Duration::ZERO);
    while !matches!(child.next().await, Output::Exited(_) | Output::Lost(_)) {}
    child.forget();
}

#[derive(Deserialize)]
struct Said {
    text: String,
    #[serde(default)]
    language: Option<String>,
}

/// Has a server listen. It gives up by itself once nobody waits any more.
async fn ask(address: &str, manner: &Manner, sound: &[u8]) -> Result<Heard> {
    let context = manner.context.map(|context| context.to_string());
    let mut fields = vec![
        ("response_format", "verbose_json"),
        ("no_timestamps", "true"),
        // Only how sure it is of the language: that takes as long as the rest.
        ("no_language_probabilities", "true"),
        ("language", &manner.language),
    ];
    fields.extend(context.as_deref().map(|context| ("audio_ctx", context)));
    let (kind, body) = form(&fields, sound);
    let request = Request::post(format!("{address}/inference")).header(CONTENT_TYPE, kind).body(body);
    let answer = web::member(request.map_err(anyhow::Error::from)?, super::LIMIT, LARGEST).await;
    let answer = answer.map_err(|_| Error::Refused("whisper-server ended before it was done. Try again.".into()))?;
    match serde_json::from_slice::<Said>(answer.body()) {
        Ok(Said { text, language }) if answer.status() == StatusCode::OK => Ok(Heard { text, language }),
        _ => refuse!("whisper-server answered {} and no text. See its model in the Voice settings.", answer.status()),
    }
}

/// Runs a program for one recording.
async fn once(app: &App, program: &Program, manner: &Manner, sound: &[u8]) -> Result<Heard> {
    let mut command = Command::new(&program.path);
    command.current_dir(&app.dir).arg("-m").arg(&program.model);
    command.args(["-f", "-", "-t", &threads(), "-l", &manner.language, "-ng", "-nt"]);
    if let Some(context) = manner.context {
        command.args(["-ac", &context.to_string()]);
    }
    let Captured { status, stdout, stderr, .. } = capture(command, sound, super::LIMIT, LARGEST, || {}).await?;
    let status = status.ok_or_else(|| anyhow!("it was still running"))?;
    if !status.success() {
        refuse!("{} failed ({status}). See it and its model in the Voice settings.", name(&program.path));
    }
    let said = String::from_utf8_lossy(&stderr);
    let language = said.split_once("auto-detected language: ").and_then(|(_, rest)| rest.split(' ').next());
    Ok(Heard { text: String::from_utf8_lossy(&stdout).into(), language: language.map(Into::into) })
}
