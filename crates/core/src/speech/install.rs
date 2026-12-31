//! Bringing a model, giving one up and taking one away. A model that has come whole becomes the one in use.

use super::{
    File,
    catalogue::{Runtime, entry, plain},
    engine::backend,
    language, link,
    models::{Added, Shelf, gone, is_added, part},
    shelf, status,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    providers::{self, Archive, bring},
    router::Ctx,
};
use api::{
    Empty,
    speech::{Backend, Config, Engine, InstallParams, Status, UninstallParams},
};
use host::task::Task;
use parking_lot::Mutex;
use std::{
    env::consts::{ARCH, OS},
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use tokio::sync::Notify;

#[derive(Default)]
pub struct Installs {
    state: Mutex<State>,
    /// A model is being taken away.
    removes: AtomicBool,
}

#[derive(Default)]
struct State {
    going: Option<Going>,
    /// Why the last one did not come.
    error: Option<String>,
    /// The one that has just come, and the choice before it: whoever gives it up as it lands gets that back.
    landed: Option<(String, Before)>,
}

/// A model on its way.
struct Going {
    id: String,
    /// What runs it is replaced as well.
    has_runtime: bool,
    far: u64,
    whole: u64,
    stop: Arc<Notify>,
    /// `None` once somebody waits for its end.
    work: Option<Task<()>>,
}

/// A model, and the path that won over it.
type Before = (String, String);

/// What the status says of it all.
pub struct Progress {
    pub model: Option<String>,
    pub far: u64,
    pub whole: u64,
    pub error: Option<String>,
}

impl Installs {
    pub fn progress(&self) -> Progress {
        let State { going, error, .. } = &*self.state.lock();
        let (far, whole) = going.as_ref().map_or((0, 0), |going| (going.far, going.whole));
        Progress { model: going.as_ref().map(|going| going.id.clone()), far, whole, error: error.clone() }
    }

    /// What runs the models of a kind is being replaced, or a model is being taken away.
    pub fn is_in_the_way(&self, of: Option<Backend>) -> bool {
        let runtime = |backend: Option<Backend>| Runtime::of(backend, OS, ARCH).map(|runtime| runtime.folder);
        let replaces = |going: &Going| going.has_runtime && runtime(kind(&going.id)) == runtime(of);
        self.removes.load(Relaxed) || self.state.lock().going.as_ref().is_some_and(replaces)
    }

    /// Somebody chose anew: what came before is no concern of theirs.
    pub fn forget_landed(&self) {
        self.state.lock().landed = None;
    }

    /// Gives up what is on its way, and waits until nothing of it is left.
    async fn stop(&self) {
        let work = self.state.lock().going.as_mut().and_then(|going| {
            going.stop.notify_one();
            going.work.take()
        });
        if let Some(work) = work {
            let _ = work.await;
        }
    }

    fn update(&self, change: impl FnOnce(&mut Going)) {
        self.state.lock().going.as_mut().map(change);
    }
}

fn kind(id: &str) -> Option<Backend> {
    entry(id)?.backend
}

/// Refuses while somebody dictates, for the model of that dictation would go.
fn check_free(app: &App, what: &str) -> Result<()> {
    if !app.speech.asked.lock().is_empty() || app.speech.installs.removes.load(Relaxed) {
        refuse!({ "says": "speech-busy" }, "Wait for the current operation to finish before {what}.");
    }
    Ok(())
}

pub async fn install(Ctx { app, .. }: Ctx, InstallParams { model, url }: InstallParams) -> Result<Status> {
    check_free(app, "installing")?;
    let (shelf, config) = (shelf(app), app.speech.kept.lock().file.config.clone());
    let added = match (&model, url) {
        (Some(_), Some(_)) => {
            return Err(Error::Invalid("speech.install takes either model or url, not both".into()));
        }
        (_, Some(url)) => {
            let added = Added::from(&url).map_err(|why| Error::Invalid(why.into()))?;
            Some(shelf.added(&added.id).unwrap_or(added))
        }
        _ => None,
    };
    let id = added.as_ref().map(|added| added.id.clone()).or(model).unwrap_or(config.model);
    super::check_model(&shelf, &id, added.is_some())?;
    let added = added.or_else(|| shelf.added(&id));
    // It becomes the model in use: refused now, rather than at the first recording.
    if config.engine == Engine::Local && kind(&id) == Some(Backend::Cohere) {
        language::for_cohere(&config.language, None)?;
    }
    if begin(app, &shelf, &id, added)? {
        activate(app, id, None).await?;
    }
    Ok(status(app))
}

/// Brings what is not there. Says whether all of it is.
fn begin(app: &'static App, shelf: &Shelf, id: &str, added: Option<Added>) -> Result<bool> {
    let (needed, runtime) = (kind(id), Runtime::of(kind(id), OS, ARCH));
    if needed.is_some() && runtime.is_none() {
        refuse!(
            { "says": "speech-system", "os": OS, "arch": ARCH },
            "Boite has nothing that runs this model on {OS} with {ARCH}."
        );
    }
    let runtime = runtime.filter(|_| !shelf.runs(needed));
    let had_model = shelf.has(id);
    let mut state = app.speech.installs.state.lock();
    if state.going.is_some() {
        refuse!({ "says": "speech-downloading" }, "A download is already running. Wait for it, or cancel it.");
    }
    (state.error, state.landed) = (None, None);
    if runtime.is_none() && had_model {
        return Ok(true);
    }
    if let Some(added) = &added {
        shelf.keep(added)?;
    }
    let stop = Arc::new(Notify::new());
    let has_runtime = runtime.is_some();
    let steps = steps(shelf, id, runtime);
    // The size of a link is only known once its server says it.
    let whole =
        if added.is_some() && !had_model { 0 } else { steps.iter().map(|step| step.archive.archive_bytes).sum() };
    let work = host::task::spawn(work(app, id.into(), added.filter(|_| !had_model), steps, stop.clone()));
    state.going = Some(Going { id: id.into(), has_runtime, far: 0, whole, stop, work: Some(work) });
    Ok(false)
}

/// A file to bring.
struct Step {
    name: &'static str,
    archive: Archive,
    /// The file it becomes, or the folder of what it holds.
    to: PathBuf,
    /// The folder of that in the archive, for one that is unpacked.
    inner: Option<&'static str>,
}

/// The files of the catalogue that are not there, after what runs them.
fn steps(shelf: &Shelf, id: &str, runtime: Option<Runtime>) -> Vec<Step> {
    let runtime = runtime.map(|runtime| Step {
        to: shelf.runtime(&runtime),
        name: runtime.name,
        inner: Some(runtime.inner),
        archive: runtime.archive,
    });
    let files = entry(id).into_iter().flat_map(|entry| {
        entry.archives().map(|(path, archive)| Step { name: entry.name, archive, to: shelf.0.join(path), inner: None })
    });
    runtime.into_iter().chain(files.filter(|step| !step.to.is_file())).collect()
}

/// The whole of an installation, whatever becomes of it.
async fn work(app: &'static App, id: String, added: Option<Added>, steps: Vec<Step>, stop: Arc<Notify>) {
    let (shelf, before) = (shelf(app), app.speech.kept.lock().file.config.clone());
    let is_new = !shelf.has(&id);
    // On its own, so that whatever goes wrong with it is heard of here.
    let mut brings = host::task::spawn(bring(app, added, steps));
    let done = tokio::select! {
        done = &mut brings => Some(done.map_err(Error::from).flatten()),
        () = stop.notified() => {
            brings.abort();
            let _ = brings.await;
            None
        }
    };
    let error = match done {
        Some(Ok(())) => activate(app, id, is_new.then_some((before.model, before.model_path))).await.err(),
        Some(Err(error)) => {
            // A link that leads to no model leaves no row. One that stopped halfway goes on from there.
            if is_added(&id) && !shelf.files(&id).iter().any(|file| file.is_file() || part(file).exists()) {
                let _ = shelf.remove(&id);
            }
            Some(error)
        }
        None => is_new.then(|| shelf.remove(&id).err()).flatten().map(Error::from),
    };
    let mut state = app.speech.installs.state.lock();
    if let Some(error) = error {
        if let Error::Internal(error) = &error {
            log!("a speech model did not come: {error:#}");
        }
        state.error = Some(error.problem().message);
    }
    state.going = None;
}

async fn bring(app: &'static App, added: Option<Added>, mut steps: Vec<Step>) -> Result<()> {
    if let Some(added) = &added {
        steps.push(look(app, added).await?);
    }
    let mut before = 0;
    for Step { name, archive, to, inner } in steps {
        let part = part(&to);
        fs::create_dir_all(to.parent().unwrap_or(&to))?;
        bring::check_room(name, &archive, &part)?;
        let far = |far| app.speech.installs.update(|going| going.far = before + far);
        bring::download(name, &archive, &part, far).await?;
        if !archive.sha256.is_empty() {
            bring::check(&archive, &part).await?;
        }
        // What was known of it while it was unfinished.
        gone(&part.with_added_extension("json"))?;
        before += archive.archive_bytes;
        let Some(inner) = inner else {
            if let Err(error) = fs::rename(&part, &to) {
                gone(&part)?;
                return Err(error.into());
            }
            continue;
        };
        let shelf = shelf(app);
        let unpacked = shelf.0.join(".unpacked");
        gone(&unpacked)?;
        let release = Archive { version: ".unpacked".into(), ..archive };
        bring::shelve(providers::Shelf::at(shelf.0), release, &part).await?;
        app.speech.slot.end().await;
        gone(&to)?;
        fs::rename(unpacked.join(inner), to)?;
        gone(&unpacked)?;
    }
    Ok(())
}

/// The step for the file of a link, once its server says what it has.
async fn look(app: &App, added: &Added) -> Result<Step> {
    let (shelf, bytes) = (shelf(app), link::length(added).await?);
    let to = shelf.files(&added.id).swap_remove(0);
    // What there is of it may be of another file, that the server had then.
    if added.bytes != bytes {
        gone(&part(&to))?;
        shelf.keep(&Added { bytes, ..added.clone() })?;
    }
    app.speech.installs.update(|going| going.whole += bytes);
    Ok(Step { name: "The model", archive: plain(added.url.clone(), bytes, ""), to, inner: None })
}

/// Uses a model from here on. A path that somebody chose gives way to it.
async fn activate(app: &App, id: String, before: Option<Before>) -> Result<()> {
    let file = app.speech.kept.lock().file.clone();
    let config = Config { model: id.clone(), model_path: String::new(), ..file.config.clone() };
    app.speech.keep(app, File { config, ..file })?;
    app.speech.installs.state.lock().landed = before.map(|before| (id, before));
    app.speech.slot.end().await;
    Ok(())
}

pub async fn cancel(Ctx { app, .. }: Ctx, _: Empty) -> Result<Status> {
    let installs = &app.speech.installs;
    installs.stop().await;
    let landed = installs.state.lock().landed.take();
    let file = app.speech.kept.lock().file.clone();
    // It landed while the word was on its way: nobody is left with a model they turned down.
    if let Some((id, (model, model_path))) = landed.filter(|(id, _)| *id == file.config.model)
        && !installs.removes.swap(true, Relaxed)
    {
        let _free = Free(installs);
        app.speech.slot.end().await;
        shelf(app).remove(&id)?;
        let config = Config { model, model_path, ..file.config.clone() };
        app.speech.keep(app, File { config, ..file })?;
    }
    Ok(status(app))
}

struct Free<'a>(&'a Installs);

impl Drop for Free<'_> {
    fn drop(&mut self) {
        self.0.removes.store(false, Relaxed);
    }
}

pub async fn uninstall(ctx: Ctx, UninstallParams { model }: UninstallParams) -> Result<Status> {
    let (app, installs) = (ctx.app, &ctx.app.speech.installs);
    check_free(app, "removing the model")?;
    if let Some(id) = &model {
        super::check_id(id)?;
    }
    installs.removes.store(true, Relaxed);
    let free = Free(installs);
    let is_going = installs.progress().model.is_some_and(|going| model.as_ref().is_none_or(|id| *id == going));
    installs.forget_landed();
    if is_going {
        installs.stop().await;
    }
    // Windows removes no file that somebody reads.
    app.speech.slot.end().await;
    let shelf = shelf(app);
    installs.state.lock().error = None;
    match model {
        None => shelf.clear()?,
        Some(id) => {
            shelf.remove(&id)?;
            let file = app.speech.kept.lock().file.clone();
            if file.config.model == id {
                let next = shelf.all().into_iter().find(|model| model.installed).map(|model| model.id);
                let itself = entry(&id).filter(|entry| !entry.is_old).map(|_| id.clone());
                let model = next.or(itself).unwrap_or_else(|| super::first_choice().into());
                if model != id {
                    let config = Config { model, ..file.config.clone() };
                    app.speech.keep(app, File { config, ..file })?;
                }
            }
        }
    }
    drop(free);
    Ok(status(app))
}

/// Whether what runs whisper.cpp is there but answers slower than the one there is now.
pub fn is_outdated(shelf: &Shelf, config: &Config) -> bool {
    let Some(runtime) = Runtime::of(None, OS, ARCH).filter(|_| backend(config).is_none()) else { return false };
    let folder = shelf.runtime(&runtime);
    folder.join("whisper-cli.exe").is_file() && !folder.join("whisper-server.exe").is_file()
}
