//! Providers: the agents Boite can run, what their files say of them, and where this machine has them.
//!
//! The list is read as a whole, at the start and whenever something may have changed it. An agent at work keeps what
//! it was started with.

mod file;
mod find;
mod local;
pub mod models;

use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    router::{Ctx, Routes},
    store::Tx,
};
use agents::{Env, Protocol};
use api::{AccountId, Json, providers};
pub use file::AuthKind;
use file::{File, Kind, Login, Profile};
use find::{Places, Program, Search, Unsure, Versions};
use parking_lot::Mutex;
use providers::{Listing, Rejected};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    env,
    ops::Deref,
    path::PathBuf,
    sync::Arc,
};
use tokio::task::{JoinSet, spawn_blocking};

macro_rules! shipped {
    ($($name:literal)+) => {
        [$(($name, include_str!(concat!("../../../../packages/core/src/providers/shipped/", $name, ".json")))),+]
    };
}

const SHIPPED: [(&str, &str); 11] =
    shipped!("antigravity" "claude" "codex" "dsh" "grok" "hermes" "muse" "opencode" "opencode-v2" "pi" "vibe");
/// Repeats what it is told, for the tests. Its program is this one.
const ECHO: [(&str, &str); 1] = shipped!("echo");

/// The agents a person turned on or off, by id.
const SWITCHES: &str = "providers";
const VERSIONS: &str = "versions";

#[derive(Default)]
pub struct Providers {
    now: Mutex<Arc<Loaded>>,
    /// Held while the files are read: of two readings, the last to start is the last to count.
    reading: Mutex<()>,
    /// Held by whoever asks an account's agent for its models.
    asking: Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>,
}

#[derive(Default)]
struct Loaded {
    all: Vec<Arc<Provider>>,
    rejected: Vec<Rejected>,
}

/// One agent. What its file says is within reach of it.
pub struct Provider {
    file: File,
    /// What the file says of this system.
    pub profile: Profile,
    pub places: Places,
    /// Where the file is, when it is the person's own.
    own: Option<PathBuf>,
    enabled: bool,
    /// `None` when this build does not speak it.
    pub protocol: Option<Protocol>,
    /// Its program, `None` when this machine does not have it.
    pub program: Option<Program>,
    /// What the program is started with, always.
    pub args: Vec<String>,
    shown: Json<providers::Provider>,
}

impl Deref for Provider {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<providers::List>(|view, _| Ok(view.app.providers.now.lock().listing()));
    routes.call::<providers::Reload, _>(|ctx, _| reloaded(ctx, |_| Ok(())));
    routes.call::<providers::SetEnabled, _>(|ctx, asked| {
        reloaded(ctx, move |tx| {
            tx.app.providers.get(&asked.provider_id)?;
            let mut switches: BTreeMap<String, bool> = tx.document(SWITCHES)?;
            switches.insert(asked.provider_id, asked.enabled);
            tx.put_document(SWITCHES, &switches)
        })
    });
    routes.call::<providers::AddLocal, _>(local::add);
    routes.call::<providers::RemoveLocal, _>(local::remove);
    routes.call::<providers::Probe, _>(models::probe);
}

/// Makes a change and reads the files again, which is too slow for a socket.
async fn reloaded(ctx: Ctx, change: impl FnOnce(&mut Tx) -> Result<()> + Send + 'static) -> Result<Listing> {
    spawn_blocking(move || {
        ctx.app.write(change)?;
        reload(ctx.app)
    })
    .await?
}

/// Reads every file and looks for every agent, and gives a login to those that have none yet.
pub fn reload(app: &'static App) -> Result<Listing> {
    let reading = app.providers.reading.lock();
    let (switches, versions) = app.read(|view| Ok((view.document(SWITCHES)?, view.document(VERSIONS)?)))?;
    let (loaded, unsure) = Loaded::read(app, &switches, &versions);
    *app.providers.now.lock() = Arc::new(loaded);
    drop(reading);
    let listing = app.write(|tx| {
        let listing = app.providers.now.lock().listing();
        tx.emit(&providers::Updated(listing.clone()));
        accounts::seed(tx)?;
        Ok(listing)
    })?;
    if !unsure.is_empty() {
        tokio::spawn(async move {
            if let Err(error) = learn(app, unsure).await {
                log!("versions of the agents: {error:?}");
            }
        });
    }
    Ok(listing)
}

/// Asks programs for their versions, and reads the files again with what they said.
async fn learn(app: &'static App, unsure: Vec<Unsure>) -> Result<()> {
    let said = unsure.into_iter().map(find::ask).collect::<JoinSet<_>>().join_all().await;
    spawn_blocking(move || {
        app.write(|tx| {
            let mut versions: Versions = tx.document(VERSIONS)?;
            versions.extend(said);
            tx.put_document(VERSIONS, &versions)
        })?;
        reload(app).map(drop)
    })
    .await?
}

impl Providers {
    pub fn get(&self, id: &str) -> Result<Arc<Provider>> {
        let known = self.now.lock().all.iter().find(|provider| provider.id == id).cloned();
        known.ok_or_else(|| Error::missing("agent", id))
    }

    /// Those a conversation can start with.
    pub fn available(&self) -> Vec<Arc<Provider>> {
        self.now.lock().all.iter().filter(|provider| provider.runnable().is_ok()).cloned().collect()
    }
}

impl Loaded {
    /// Also gives the programs whose version is missing to say whose they are.
    fn read(app: &App, switches: &BTreeMap<String, bool>, versions: &Versions) -> (Self, Vec<Unsure>) {
        let mut loaded = Self::default();
        let mut search = Search::new(versions);
        let echo = env::var("BOITE_ECHO").is_ok_and(|on| on == "1");
        let shipped = SHIPPED.iter().chain(ECHO.iter().filter(|_| echo));
        let shipped = shipped.map(|(name, text)| (None, format!("{name}.json"), text.to_string()));
        let own = local::files(app).map(|(path, text)| (Some(path.clone()), path.to_string_lossy().into_owned(), text));
        for (own, name, text) in shipped.chain(own) {
            let read = file::read(&name, &text).and_then(|file| {
                if loaded.all.iter().any(|provider| provider.id == file.id) {
                    let message = format!("There already is an agent with the id {}.", file.id);
                    let expected = "an id no other agent uses".into();
                    return Err(Rejected { file: name, field: "id".into(), expected, message });
                }
                Ok(file)
            });
            match read {
                Ok(file) => {
                    let switch = switches.get(&file.id).copied();
                    let provider = Provider::new(app, own, file, switch, &text, &mut search);
                    loaded.all.push(Arc::new(provider));
                }
                Err(rejected) => loaded.rejected.push(rejected),
            }
        }
        (loaded, search.unsure)
    }

    fn listing(&self) -> Listing {
        let loaded = self.all.iter().map(|provider| provider.shown.clone()).collect();
        Listing { loaded, rejected: self.rejected.clone() }
    }
}

impl Provider {
    /// `text` is what `file` was read from.
    fn new(
        app: &App,
        own: Option<PathBuf>,
        mut file: File,
        switch: Option<bool>,
        text: &str,
        search: &mut Search,
    ) -> Self {
        let places = Places::new(&app.dir, &app.program, &file.id);
        let profile = file.profiles.remove(env::consts::OS).unwrap_or_default();
        let said: Map<String, Value> = serde_json::from_str(text).expect("it was just read");
        let enabled = switch.unwrap_or(said.get("experimental") != Some(&json!(true)));
        let protocol = serde_json::from_value(json!(file.speaks)).ok();
        let unsure = search.unsure.len();
        let program = if own.is_none() && file.speaks == "echo" {
            Some(Program { path: app.program.to_string_lossy().into_owned(), script: None })
        } else {
            search.find(&profile, &places)
        };
        if !enabled {
            // Nothing of it is started, not even for its version.
            search.unsure.truncate(unsure);
        }
        let script = program.iter().filter_map(|program| program.script.clone());
        let args = script.chain(profile.launch.args.iter().cloned()).collect();
        let shown = Json::trusted("{}".into());
        let mut provider = Self { file, profile, places, own, enabled, protocol, program, args, shown };
        provider.shown = provider.show(said);
        provider
    }

    /// What a client receives: the fields of the file that it knows, and how this machine stands.
    fn show(&self, said: Map<String, Value>) -> Json<providers::Provider> {
        let told =
            ["id", "name", "shortName", "protocol", "models", "capabilities", "experimental", "deprecated"].as_slice();
        let mut shown: Map<_, _> = said.into_iter().filter(|(name, _)| told.contains(&name.as_str())).collect();
        let mut here = json!({
            "source": if self.own.is_some() { "user" } else { "shipped" },
            "available": self.program.is_some() && self.protocol.is_some(),
            "enabled": self.enabled,
            "executable": self.program.as_ref().map(Program::shown),
            "login": self.login.as_ref().map_or(json!(false), |login| json!({ "kind": self.login_kind(login) })),
            "alwaysIsolated": self.isolation.always_isolated,
            "install": null,
        });
        if self.auth.optional {
            here["signInOptional"] = json!(true);
        }
        shown.extend(here.as_object().cloned().unwrap_or_default());
        Json::trusted(Value::Object(shown).to_string())
    }

    fn login_kind(&self, login: &Login) -> &'static str {
        match login {
            _ if self.speaks == "codex-appserver" => "device",
            Login { terminal: true, .. } => "terminal",
            Login { acp: Some(_), .. } => "acp",
            _ => "command",
        }
    }

    /// Its protocol and its program, or why it cannot run.
    pub fn runnable(&self) -> Result<(Protocol, &str)> {
        let program = self.installed()?;
        match self.protocol {
            Some(protocol) => Ok((protocol, &program.path)),
            None => refuse!("This version of Boite cannot run {} yet.", self.name),
        }
    }

    pub fn installed(&self) -> Result<&Program> {
        match &self.program {
            _ if !self.enabled => {
                refuse!("{} is turned off on this machine. Turn it on in Settings > Providers to use it.", self.name)
            }
            Some(program) => Ok(program),
            None => refuse!("{} is not installed on this machine.", self.name),
        }
    }

    /// Whether a command that starts with `name` is one of its program.
    pub fn is_named(&self, name: &str) -> bool {
        self.profile.executable.iter().any(|place| match place.kind {
            Kind::Path => place.value == name,
            Kind::Npm => place.value.split_once('#').is_some_and(|(_, program)| program == name),
            Kind::File => false,
        })
    }

    /// The variables it starts with, for an account whose credentials live in `folder`.
    pub fn env(&self, folder: Option<&str>) -> Env {
        let unset = self.profile.unset_env.iter().map(|name| (name.clone(), None));
        let shared = self.file.env.iter().chain(&self.profile.env);
        let shared = shared.filter_map(|(name, value)| Some((name.clone(), Some(self.places.fill(value)?))));
        let own = self.profile.isolation.iter().filter_map(|(name, value)| {
            Some((name.clone(), Some(self.places.fill(&value.replace("{isolationDir}", folder?))?)))
        });
        unset.chain(shared).chain(own).collect()
    }
}
