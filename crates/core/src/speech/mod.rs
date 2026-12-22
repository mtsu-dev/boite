//! Dictation: a recording comes in, its text goes back, and nothing of either stays here.
//!
//! Who listens is a [program](local) of this machine or a [service](cloud). The choice and the keys are in a file of
//! their own, that only this user reads: a copy of the journal opens nothing.

mod cloud;
mod local;
mod sound;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    hub::ClientId,
    policy,
    router::{Ctx, Routes},
    server::write_private,
    store::View,
};
use api::{
    DONE, Done, Empty,
    secrets::Typed,
    speech::{
        Cancel, CancelParams, Config, Configure, ConfigureParams, Engine, Heard, Install, KeyState, Models, Read,
        ReadConfig, Service, Status, Transcribe, TranscribeParams, Warm,
    },
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path, sync::Arc, time::Duration};
use tokio::{sync::Notify, time::timeout};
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
    asked: Mutex<Vec<Asked>>,
    program: local::Slot,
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

struct Asked {
    client: ClientId,
    id: String,
    stop: Arc<Notify>,
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Read>(|view, _| Ok(status(view.app)));
    routes.read::<ReadConfig>(|view: &View, _| Ok(view.app.speech.kept.lock().file.config.clone()));
    routes.call::<Configure, _>(configure);
    routes.call::<Install, _>(|_, _| async {
        refuse!(
            "This Boite has no speech model of its own yet. Under Advanced, name whisper-server or whisper-cli and the \
             file of a model, or choose the API."
        )
    });
    routes.call::<Warm, _>(warm);
    routes.call::<Transcribe, _>(transcribe);
    routes.call::<Cancel, _>(cancel);
}

/// Reads the choice. One that makes no sense stays there until somebody chooses again.
pub fn open(app: &App) {
    let mut kept = Kept { revision: revision(), ..Kept::default() };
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
}

/// The choice in a folder of Boite, this one's or that of the one before it.
fn read(folder: &Path) -> anyhow::Result<Option<File>> {
    match fs::read(folder.join(FILE)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        text => Ok(Some(serde_json::from_slice(&Zeroizing::new(text?))?)),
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

fn revision() -> String {
    let letters: [u8; 20] = api::random("");
    String::from_utf8_lossy(&letters).into()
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

    fn is_ready(&self) -> bool {
        let has_one = match self.file.config.engine {
            Engine::Local => local::is_ready(&self.file.config),
            Engine::Api => self.services().next().is_some(),
        };
        has_one && !self.is_broken
    }
}

impl Speech {
    /// Keeps a choice, on the disk first. Whoever waits for a text of the last one waits no more.
    fn keep(&self, app: &App, file: File) -> Result<()> {
        let mut kept = self.kept.lock();
        file.learn(app);
        write_private(&app.dir.join(FILE), &Zeroizing::new(serde_json::to_vec(&file)?))?;
        let same = |service| kept.file.key(service) == file.key(service);
        *kept = Kept {
            groq: if same(Service::Groq) { kept.groq } else { KeyState::default() },
            openrouter: if same(Service::Openrouter) { kept.openrouter } else { KeyState::default() },
            revision: revision(),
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
    let kept = app.speech.kept.lock().clone();
    Status {
        ready: kept.is_ready(),
        local_ready: local::is_ready(&kept.file.config),
        groq_key_set: !kept.file.groq_key.is_empty(),
        openrouter_key_set: !kept.file.openrouter_key.is_empty(),
        groq_key_state: kept.groq,
        openrouter_key_state: kept.openrouter,
        error: kept.is_broken.then(|| format!("{FILE} makes no sense. Choose an engine and save to write it again.")),
        // A service is paid for each of them.
        preview_interval_ms: if kept.file.config.engine == Engine::Api { 2500 } else { 1500 },
        engine: kept.file.config.engine,
        revision: kept.revision,
        models: Models::default(),
    }
}

async fn configure(Ctx { app, .. }: Ctx, asked: ConfigureParams) -> Result<Status> {
    let ConfigureParams { config, groq_key, openrouter_key } = asked;
    check(&config)?;
    if config.engine == Engine::Api {
        policy::check_sound()?;
    }
    let before = app.speech.kept.lock().file.clone();
    let file = File {
        groq_key: key("groqKey", groq_key)?.unwrap_or(before.groq_key),
        openrouter_key: key("openrouterKey", openrouter_key)?.unwrap_or(before.openrouter_key),
        config,
    };
    app.speech.keep(app, file)?;
    app.speech.program.end().await;
    Ok(status(app))
}

fn check(config: &Config) -> Result<()> {
    let language = config.language.as_bytes();
    if !(language.is_empty() || language.len() == 2 && language.iter().all(u8::is_ascii_lowercase)) {
        return Err(Error::Invalid("language: two letters such as en or fr, or nothing to have it detected".into()));
    }
    for (name, path) in [("executable", &config.executable), ("modelPath", &config.model_path)] {
        if path.len() > LONGEST_PATH || !(path.is_empty() || Path::new(path).is_absolute()) {
            return Err(Error::Invalid(format!("{name}: a whole path on this machine, or nothing")));
        }
    }
    Ok(())
}

fn key(name: &str, typed: Option<Typed>) -> Result<Option<Zeroizing<String>>> {
    let key = typed.map(Typed::open);
    match &key {
        Some(key) if key.len() > LONGEST_KEY => {
            Err(Error::Invalid(format!("{name}: a key has {LONGEST_KEY} characters at most")))
        }
        Some(key) if key.contains(char::is_whitespace) => {
            Err(Error::Invalid(format!("{name}: a key has no spaces and no line breaks")))
        }
        _ => Ok(key),
    }
}

async fn warm(Ctx { app, .. }: Ctx, _: Empty) -> Result<Done> {
    let config = app.speech.kept.lock().file.config.clone();
    if config.engine == Engine::Local && local::is_ready(&config) {
        // Whoever dictates next is told why it does not start.
        tokio::spawn(async move { app.speech.program.warm(app, &config).await });
    }
    Ok(DONE)
}

async fn transcribe(Ctx { app, client, .. }: Ctx, asked: TranscribeParams) -> Result<Heard> {
    let id = &asked.request_id;
    if !(1..=64).contains(&id.len()) || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
        return Err(Error::Invalid("requestId: 1 to 64 letters, digits or hyphens".into()));
    }
    let kept = app.speech.kept.lock().clone();
    if !kept.is_ready() {
        refuse!("Dictation is not ready on this machine. Its owner sets it up in the Voice settings.");
    }
    let is_word = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase());
    if asked.language.as_ref().is_some_and(|name| name.len() > 24 || !name.split(' ').all(is_word)) {
        return Err(Error::Invalid("language: what a preview answered, in small letters".into()));
    }
    if asked.revision != kept.revision {
        refuse!("The Voice settings changed while you spoke. Record it again.");
    }
    let sound = sound::read(&asked.audio)?;
    let turn = Turn::take(app, client, asked.request_id.clone(), kept.file.config.engine)?;
    let gone = app.hub.lock().departure(client);
    let work = async {
        match kept.file.config.engine {
            Engine::Local => app.speech.program.hear(app, &kept.file.config, &asked, &sound).await,
            Engine::Api => services(app, &kept, &sound).await,
        }
    };
    let heard = tokio::select! {
        heard = timeout(LIMIT, work) => match heard {
            Ok(heard) => heard?,
            Err(_) => refuse!("The text took more than {} minutes and was given up.", LIMIT.as_secs() / 60),
        },
        () = turn.stop.notified() => refuse!("The dictation was cancelled."),
        () = gone => refuse!("The dictation was cancelled."),
    };
    if heard.text.len() > LONGEST_TEXT {
        refuse!("What came back is no text of a dictation.");
    }
    // It comes a sentence a line, and reads as one.
    let text: Vec<_> = heard.text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    Ok(Heard { text: text.join(" "), ..heard })
}

/// Asks the services one after the other. The last one says why there is no text.
async fn services(app: &App, kept: &Kept, sound: &[u8]) -> Result<Heard> {
    let mut why = Error::Refused("No service has a key that works. See the Voice settings.".into());
    for service in kept.services() {
        let key = kept.file.key(service);
        match cloud::hear(service, key, &kept.file.config.language, sound).await {
            Ok(text) => {
                app.speech.judge(service, key, KeyState::Working);
                return Ok(Heard { text, language: None });
            }
            Err(trouble) => {
                if trouble.is_key {
                    app.speech.judge(service, key, KeyState::Rejected);
                }
                why = trouble.why;
            }
        }
    }
    Err(why)
}

async fn cancel(Ctx { app, client, .. }: Ctx, CancelParams { request_id }: CancelParams) -> Result<Done> {
    let asked = app.speech.asked.lock();
    asked.iter().filter(|one| one.client == client && one.id == request_id).for_each(|one| one.stop.notify_one());
    Ok(DONE)
}

/// The place of somebody who waits for a text. It is free again once dropped.
struct Turn {
    app: &'static App,
    stop: Arc<Notify>,
}

impl Turn {
    /// One for each connection. A program of this machine listens to one at a time, a service to two.
    fn take(app: &'static App, client: ClientId, id: String, engine: Engine) -> Result<Self> {
        let mut asked = app.speech.asked.lock();
        let room = if engine == Engine::Local { 1 } else { 2 };
        if asked.len() >= room || asked.iter().any(|one| one.client == client) {
            refuse!("Another dictation is being written. Try again in a moment.");
        }
        let stop = Arc::new(Notify::new());
        asked.push(Asked { client, id, stop: stop.clone() });
        Ok(Self { app, stop })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.app.speech.asked.lock().retain(|one| !Arc::ptr_eq(&one.stop, &self.stop));
    }
}
