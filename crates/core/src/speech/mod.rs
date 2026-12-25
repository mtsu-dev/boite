//! Dictation: a recording comes in, its text goes back, and nothing of either stays here.
//!
//! Who listens is a [model](catalogue) on this machine, that [something](engine) runs, or a [service](cloud). The
//! choice and the keys are in a file of their own, that only this user reads: a copy of the journal opens nothing.

mod catalogue;
mod cloud;
mod ear;
mod engine;
mod install;
mod language;
mod link;
mod models;
mod sound;
mod streams;
mod turn;
mod whisper;
mod whistle;

use crate::{
    App,
    disk::write_private,
    error::{Error, Result, log},
    policy,
    router::{Ctx, Routes},
    store::View,
    token,
};
use api::{
    DONE, Done, Empty,
    secrets::Typed,
    speech::{
        Backend, Cancel, Config, Configure, ConfigureParams, Engine, Install, InstallCancel, KeyState, Models, Read,
        ReadConfig, Service, Status, StreamChunk, StreamFinish, StreamStart, Transcribe, Uninstall, Warm,
    },
};
use catalogue::{CATALOGUE, Runtime, entry};
use engine::Program;
use models::Shelf;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    env::consts::{ARCH, OS},
    fs,
    io::ErrorKind,
    path::Path,
    time::Duration,
};
use tokio::time::timeout;
use zeroize::Zeroizing;

const FILE: &str = "speech.json";
/// How long somebody waits for a text.
const LIMIT: Duration = Duration::from_secs(180);
const LONGEST_TEXT: usize = 100_000;
/// A path, and a key.
const LONGEST_PATH: usize = 4096;
const LONGEST_KEY: usize = 512;

#[derive(Default)]
pub struct Speech {
    kept: Mutex<Kept>,
    /// Who waits for a text.
    asked: Mutex<Vec<turn::Asked>>,
    slot: engine::Slot,
    live: Mutex<Option<streams::Live>>,
    installs: install::Installs,
}

#[derive(Clone, Default)]
struct Kept {
    file: File,
    revision: String,
    /// What each service made of its key. Only a dictation tells.
    groq: KeyState,
    openrouter: KeyState,
    /// The file made no sense, and waits to be written again.
    is_broken: bool,
}

/// As it is on the disk, where the Boite before this one had it too.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    #[serde(flatten)]
    config: Config,
    #[serde(default)]
    groq_key: Zeroizing<String>,
    #[serde(default)]
    openrouter_key: Zeroizing<String>,
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Read>(|view, _| Ok(status(view.app)));
    routes.read::<ReadConfig>(|view: &View, _| Ok(view.app.speech.kept.lock().file.config.clone()));
    routes.call::<Configure, _>(configure);
    routes.call::<Install, _>(install::install);
    routes.call::<InstallCancel, _>(install::cancel);
    routes.call::<Uninstall, _>(install::uninstall);
    routes.call::<Warm, _>(warm);
    routes.call::<Transcribe, _>(turn::transcribe);
    routes.call::<Cancel, _>(turn::cancel);
    routes.call::<StreamStart, _>(streams::start);
    routes.call::<StreamChunk, _>(|ctx, asked| streams::more(ctx, asked, false));
    routes.call::<StreamFinish, _>(|ctx, asked| streams::more(ctx, asked, true));
}

/// The model leaves with the core.
pub async fn close(app: &App) {
    let _ = timeout(Duration::from_secs(5), app.speech.slot.end()).await;
}

/// The folder of the models.
fn shelf(app: &App) -> Shelf {
    Shelf(app.dir.join("speech"))
}

/// What a machine that nobody chose for uses.
fn first_choice() -> &'static str {
    let memory = host::machine::usable_memory().unwrap_or_default();
    catalogue::first_choice(memory, Runtime::of(Some(Backend::Parakeet), OS, ARCH).is_some())
}

/// Reads the choice. One that makes no sense stays there until somebody chooses again.
pub fn open(app: &App) {
    let mut kept = Kept { revision: token::id::<20>(""), ..Kept::default() };
    kept.file.config.model = first_choice().into();
    match read(&app.dir) {
        Ok(Some(file)) => kept.file = file,
        Ok(None) => {}
        Err(error) => {
            log!("the choice of dictation makes no sense: {error}");
            kept.is_broken = true;
        }
    }
    kept.file.learn(app);
    *app.speech.kept.lock() = kept;
    // A core that was killed left the recordings that a program was reading.
    for entry in fs::read_dir(shelf(app).0).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(whistle::FOLDER) {
            let _ = models::gone(&entry.path());
        }
    }
}

/// The choice in a folder of Boite, this one's or that of the one before it.
fn read(folder: &Path) -> anyhow::Result<Option<File>> {
    match fs::read(folder.join(FILE)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        text => {
            let mut file: File = serde_json::from_slice(&Zeroizing::new(text?))?;
            // From before there was a choice.
            if file.config.model.is_empty() {
                file.config.model = "small-q5_1".into();
            }
            Ok(Some(file))
        }
    }
}

/// Takes the choice of the Boite before this one, unless somebody chose here.
pub fn take_over(app: &App, folder: &Path) -> Result<()> {
    if app.dir.join(FILE).exists() {
        return Ok(());
    }
    match read(folder) {
        Ok(file) => file.map_or(Ok(()), |file| app.speech.keep(app, file)),
        Err(error) => {
            log!("import: the choice of dictation makes no sense and stays there: {error}");
            Ok(())
        }
    }
}

impl File {
    fn learn(&self, app: &App) {
        app.secrets.known.learn("Groq key", &self.groq_key);
        app.secrets.known.learn("OpenRouter key", &self.openrouter_key);
    }

    fn key(&self, service: Service) -> &Zeroizing<String> {
        match service {
            Service::Groq => &self.groq_key,
            Service::Openrouter => &self.openrouter_key,
        }
    }
}

impl Kept {
    /// A key that was refused is as good as none, until there is another.
    fn has(&self, service: Service) -> bool {
        let state = match service {
            Service::Groq => self.groq,
            Service::Openrouter => self.openrouter,
        };
        !self.file.key(service).is_empty() && state != KeyState::Rejected
    }

    /// The services to ask, in that order.
    fn services(&self) -> impl Iterator<Item = Service> {
        let Config { api_provider: first, fallback, .. } = self.file.config;
        let second = match first {
            Service::Groq => Service::Openrouter,
            Service::Openrouter => Service::Groq,
        };
        [first, second].into_iter().take(1 + usize::from(fallback)).filter(|service| self.has(*service))
    }
}

impl Speech {
    /// Keeps a choice, on the disk first. Whoever waits for a text of the last one waits no more.
    fn keep(&self, app: &App, file: File) -> Result<()> {
        let mut kept = self.kept.lock();
        self.installs.forget_landed();
        file.learn(app);
        write_private(&app.dir.join(FILE), &Zeroizing::new(serde_json::to_vec(&file)?))?;
        let same = |service| kept.file.key(service) == file.key(service);
        *kept = Kept {
            groq: if same(Service::Groq) { kept.groq } else { KeyState::default() },
            openrouter: if same(Service::Openrouter) { kept.openrouter } else { KeyState::default() },
            revision: token::id::<20>(""),
            is_broken: false,
            file,
        };
        self.asked.lock().iter().for_each(|asked| asked.stop.notify_one());
        Ok(())
    }

    /// What a service made of a key, if it still is the one that is kept.
    fn judge(&self, service: Service, key: &str, state: KeyState) {
        let mut kept = self.kept.lock();
        if **kept.file.key(service) == *key {
            match service {
                Service::Groq => kept.groq = state,
                Service::Openrouter => kept.openrouter = state,
            }
        }
    }
}

fn status(app: &App) -> Status {
    let (kept, shelf) = (app.speech.kept.lock().clone(), shelf(app));
    let config = &kept.file.config;
    let (backend, is_local) = (engine::backend(config), config.engine == Engine::Local);
    // A model that came or went can leave Cohere with a language it does not write.
    let trouble = if is_local && backend == Some(Backend::Cohere) { language::trouble(&config.language) } else { None };
    let local_ready = Program::of(&shelf, config).is_some();
    let has_one = if is_local {
        local_ready && !app.speech.installs.is_in_the_way(backend)
    } else {
        kept.services().next().is_some()
    };
    let broken = kept.is_broken.then(|| format!("{FILE} makes no sense. Choose an engine and save to write it again."));
    let install::Progress { model: downloading, far, whole, error } = app.speech.installs.progress();
    Status {
        ready: has_one && trouble.is_none() && broken.is_none(),
        local_ready,
        groq_key_set: !kept.file.groq_key.is_empty(),
        openrouter_key_set: !kept.file.openrouter_key.is_empty(),
        groq_key_state: kept.groq,
        openrouter_key_state: kept.openrouter,
        error: broken.or(trouble).or(error),
        preview_interval_ms: match backend {
            // A service is paid for each of them.
            _ if !is_local => 2500,
            Some(Backend::Whistle) => 1000,
            // It takes two seconds for twelve, and leaves the machine some rest.
            Some(Backend::Cohere) => 3000,
            _ => 1500,
        },
        models: Models {
            models: shelf.all(),
            installing: downloading.is_some(),
            downloading,
            downloaded_bytes: far,
            total_bytes: whole,
            can_install_runtime: Runtime::of(entry(&config.model).and_then(|entry| entry.backend), OS, ARCH).is_some(),
            runtime_outdated: install::is_outdated(&shelf, config),
            streaming: is_local && backend == Some(Backend::Nemotron),
        },
        engine: config.engine,
        revision: kept.revision,
    }
}

async fn configure(Ctx { app, .. }: Ctx, asked: ConfigureParams) -> Result<Status> {
    let ConfigureParams { mut config, groq_key, openrouter_key } = asked;
    let before = app.speech.kept.lock().file.clone();
    if config.model.is_empty() {
        config.model.clone_from(&before.config.model);
    }
    check(&config)?;
    if config.language != before.config.language {
        language::check(&config.language)?;
    }
    check_model(&shelf(app), &config.model, config.model == before.config.model)?;
    if config.engine == Engine::Api {
        policy::check_sound()?;
    } else if engine::backend(&config) == Some(Backend::Cohere) {
        language::for_cohere(&config.language, None)?;
    }
    let runs =
        |config: &Config| (config.engine, config.model.clone(), config.model_path.clone(), config.executable.clone());
    let is_other = runs(&config) != runs(&before.config);
    let file = File {
        groq_key: key("groqKey", groq_key)?.unwrap_or(before.groq_key),
        openrouter_key: key("openrouterKey", openrouter_key)?.unwrap_or(before.openrouter_key),
        config,
    };
    app.speech.keep(app, file)?;
    if is_other {
        app.speech.slot.end().await;
    }
    Ok(status(app))
}

/// Refuses what is no model's name.
fn check_id(id: &str) -> Result<()> {
    if entry(id).is_some() || models::is_added(id) {
        return Ok(());
    }
    let all: Vec<_> = CATALOGUE.iter().map(|entry| entry.id).collect();
    Err(Error::Invalid(format!("speech.model must be one of {} or custom-<12 hex>", all.join(", "))))
}

/// The same, and one that nobody added, unless it `may_be_gone`.
fn check_model(shelf: &Shelf, id: &str, may_be_gone: bool) -> Result<()> {
    check_id(id)?;
    if may_be_gone || entry(id).is_some() || shelf.added(id).is_some() {
        return Ok(());
    }
    Err(Error::Invalid(format!("speech.model: {id} is not a model on this core; add it from a link first")))
}

fn check(config: &Config) -> Result<()> {
    if !config.language.is_empty() && !language::is_code(&config.language) {
        return Err(Error::Invalid("speech.language must be empty for detection or a two-letter language code".into()));
    }
    for (name, path) in [("executable", &config.executable), ("modelPath", &config.model_path)] {
        if path.len() > LONGEST_PATH || !(path.is_empty() || Path::new(path).is_absolute()) {
            return Err(Error::Invalid(format!("speech.{name} must be empty or an absolute path on this machine")));
        }
    }
    Ok(())
}

fn key(name: &str, typed: Option<Typed>) -> Result<Option<Zeroizing<String>>> {
    let key = typed.map(Typed::open);
    match &key {
        Some(key) if key.len() > LONGEST_KEY => {
            Err(Error::Invalid(format!("speech.{name}: a key is at most {LONGEST_KEY} characters")))
        }
        Some(key) if key.contains(char::is_whitespace) => {
            Err(Error::Invalid(format!("speech.{name}: a key has no spaces and no line breaks")))
        }
        _ => Ok(key),
    }
}

async fn warm(Ctx { app, .. }: Ctx, _: Empty) -> Result<Done> {
    let config = app.speech.kept.lock().file.config.clone();
    if config.engine == Engine::Local && status(app).ready {
        // Whoever dictates next is told why it does not start.
        host::task::spawn(async move { app.speech.slot.warm(app, &config).await });
    }
    Ok(DONE)
}
