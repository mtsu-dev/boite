//! Providers: the agents Boite can run, what their files say of them, and where this machine has them.
//!
//! The list is read as a whole, at the start and whenever something may have changed it. An agent at work keeps what
//! it was started with.

pub mod acp;
pub mod claude;
pub mod codex;
pub mod dsh;
mod file;
mod find;
mod installs;
mod local;
pub mod models;
pub mod newest;
pub mod pi;
pub mod updates;

use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    mochis, policy,
    router::{Ctx, Routes},
    shared::{Shared, Turnstile},
    store::{Db, Tx},
    token, turns,
};
use agents::{Env, Protocol};
use api::{
    AccountId, Json, ThreadId,
    installs::{Cancel, Install, Skip, Uninstall, Update, Updates},
    merge,
    policy::{Block, Fault},
    providers,
    threads::Thread,
};
pub use file::{AuthKind, Format, HookSource, Install as Archive, InstallFile, Login};
use file::{File, Kind, Profile};
pub use find::behind;
use find::{Found, Places, Program, Search, Unsure, Versions};
use installs::Release;
pub use installs::{Shelf, bring, names, unpack};
use parking_lot::Mutex;
use providers::Listing;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env, mem,
    ops::Deref,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::{Notify, watch},
    task::{JoinSet, spawn_blocking},
    time::timeout,
};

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
pub const SWITCHES: &str = "providers";
const VERSIONS: &str = "programs";
/// How long a list waits for the programs that are asked for their versions.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Providers {
    now: Mutex<Arc<Loaded>>,
    /// Held while the files are read: of two readings, the last to start is the last to count.
    reading: Mutex<()>,
    /// Held by whoever asks an account's agent for its models.
    asking: Turnstile<AccountId>,
    attempts: installs::Attempts,
    checks: Shared<(), ()>,
    /// How many readings of versions are under way.
    learning: watch::Sender<usize>,
    /// The list as the clients know it.
    told: Mutex<String>,
    /// What is being done about the updates of an agent, by its id.
    doing: Mutex<HashMap<String, updates::Doing>>,
    /// Rung when a turn or an agent is over, for the updates that wait for it.
    pub ended: Notify,
}

#[derive(Default)]
struct Loaded {
    all: Vec<Arc<Provider>>,
    rejected: Vec<Fault>,
}

/// One agent. What its file says is within reach of it.
pub struct Provider {
    file: File,
    /// What the file says of this system.
    pub profile: Profile,
    pub places: Places,
    /// The release in use, when Boite installed it.
    release: Option<Release>,
    /// Where the file is, when it is the person's own.
    own: Option<PathBuf>,
    pub enabled: bool,
    /// `None` when this build does not speak it.
    pub protocol: Option<Protocol>,
    found: Found,
    /// What the program is started with, always.
    pub args: Vec<String>,
    shown: Json<providers::Provider>,
    /// Its file, to know another one from it.
    text: String,
}

impl Deref for Provider {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

pub fn routes(routes: &mut Routes) {
    routes.call::<providers::List, _>(|ctx, _| async move {
        settle(ctx.app).await;
        ctx.app.read(|view| listing(view, view.app))
    });
    routes.call::<providers::Reload, _>(|ctx, _| reloaded(ctx, |_| Ok(())));
    routes.call::<providers::SetEnabled, _>(|ctx, asked| {
        reloaded(ctx, move |tx| {
            let provider = tx.app.providers.get(&asked.provider_id)?;
            if asked.enabled {
                provider.allowed()?;
            }
            let mut switches: BTreeMap<String, bool> = tx.document(SWITCHES)?;
            switches.insert(asked.provider_id, asked.enabled);
            tx.put_document(SWITCHES, &switches)
        })
    });
    routes.call::<providers::AddLocal, _>(local::add);
    routes.call::<providers::RemoveLocal, _>(local::remove);
    routes.call::<providers::Probe, _>(models::probe);
    routes.call::<Install, _>(|ctx, asked| async move { installs::begin(ctx.app, &asked.provider_id) });
    routes.call::<Cancel, _>(installs::cancel);
    routes.call::<Uninstall, _>(installs::uninstall);
    routes.call::<Updates, _>(updates::updates);
    routes.call::<Update, _>(updates::update);
    routes.write::<Skip>(updates::skip);
}

/// Makes a change and reads the files again. Whoever asked has the programs that are right only in a certain version too.
async fn reloaded(ctx: Ctx, change: impl FnOnce(&mut Tx) -> Result<()> + Send + 'static) -> Result<Listing> {
    let app = ctx.app;
    spawn_blocking(move || {
        app.write(change)?;
        reload(app)
    })
    .await??;
    settle(app).await;
    // Those that run on one that is back go on.
    app.write(|tx| {
        tx.mochis_changed();
        mochis::consider_all(tx)
    })?;
    app.read(|view| listing(view, app))
}

/// Waits until every program that was asked for its version has answered: an agent may be there or not by what one
/// says. One that hangs holds nobody for long, and the list that has it follows.
async fn settle(app: &App) {
    let mut learning = app.providers.learning.subscribe();
    let _ = timeout(PATIENCE, learning.wait_for(|under_way| *under_way == 0)).await;
}

/// Waits for the version of a program when it decides whether the agent of a conversation is there: a core that has just
/// started does not know it yet, and would say that it is not installed.
pub fn known(app: &'static App, id: ThreadId) -> Result<()> {
    let thread = app.read(|view| view.find::<Thread>(id))?;
    let provider = thread.and_then(|thread| app.providers.get(&thread.provider_id).ok());
    if provider.is_some_and(|provider| provider.found.unsure.is_some()) {
        Handle::current().block_on(settle(app));
    }
    Ok(())
}

/// Reads every file and looks for every agent, and gives a login to those that have none yet.
pub fn reload(app: &'static App) -> Result<Listing> {
    let (listing, unsure) = read_again(app)?;
    if !unsure.is_empty() {
        app.providers.learning.send_modify(|under_way| *under_way += 1);
        tokio::spawn(async move {
            if let Err(error) = learn(app, unsure).await {
                log!("versions of the agents: {error:?}");
            }
            app.providers.learning.send_modify(|under_way| *under_way -= 1);
        });
    }
    Ok(listing)
}

/// The same, with the programs to ask for their versions.
fn read_again(app: &'static App) -> Result<(Listing, Vec<Unsure>)> {
    let reading = app.providers.reading.lock();
    let (switches, versions) = app.read(|view| Ok((view.document(SWITCHES)?, view.document(VERSIONS)?)))?;
    let now = Arc::new(Loaded::read(app, &switches, &versions));
    let before = mem::replace(&mut *app.providers.now.lock(), now.clone());
    drop(reading);
    let listing = app.write(|tx| {
        let listing = listing(tx, app)?;
        // A client that hears of a list reads its models again, so it hears of none that is the same.
        let text = serde_json::to_string(&listing)?;
        if mem::replace(&mut *app.providers.told.lock(), text.clone()) != text {
            tx.emit(&providers::Updated(listing.clone()));
        }
        accounts::seed(tx)?;
        models::drop_changed(tx, &before.all, &now.all)?;
        for provider in now.all.iter().filter(|provider| provider.is_on().is_err()) {
            turns::let_go(tx, "providerId", &provider.id)?;
        }
        Ok(listing)
    })?;
    // Nothing of an agent that is turned off is started, not even for its version.
    let on = now.all.iter().filter(|provider| provider.is_on().is_ok());
    Ok((listing, on.filter_map(|provider| provider.found.unsure.clone()).collect()))
}

/// Deletes the releases of agents that a newer one replaced while something still ran from them.
pub fn tidy(app: &'static App) {
    spawn_blocking(move || {
        for provider in app.providers.all() {
            if let Err(error) = installs::clear(app, &provider.id) {
                log!("the releases of {}: {error:?}", provider.id);
            }
        }
    });
}

/// Asks programs for their versions, and reads the files again with what they said. When one is not the right one, that
/// can name another program to ask.
async fn learn(app: &'static App, mut unsure: Vec<Unsure>) -> Result<()> {
    let mut asked = BTreeSet::new();
    loop {
        // One that did not answer is asked again another time.
        unsure.retain(|(program, _)| asked.insert(program.shown().to_string()));
        if unsure.is_empty() {
            return Ok(());
        }
        let said = unsure.into_iter().map(find::ask).collect::<JoinSet<_>>().join_all().await;
        let again = move || {
            app.write(|tx| {
                let mut versions: Versions = tx.document(VERSIONS)?;
                versions.extend(said.into_iter().flatten());
                tx.put_document(VERSIONS, &versions)
            })?;
            read_again(app)
        };
        (_, unsure) = spawn_blocking(again).await??;
    }
}

impl Providers {
    pub fn get(&self, id: &str) -> Result<Arc<Provider>> {
        let known = self.now.lock().all.iter().find(|provider| provider.id == id).cloned();
        known.ok_or_else(|| Error::missing("provider", id))
    }

    pub fn all(&self) -> Vec<Arc<Provider>> {
        self.now.lock().all.clone()
    }

    /// Those a conversation can start with.
    pub fn available(&self) -> Vec<Arc<Provider>> {
        self.all().into_iter().filter(|provider| provider.runnable().is_ok()).collect()
    }
}

impl Loaded {
    fn read(app: &App, switches: &BTreeMap<String, bool>, versions: &Versions) -> Self {
        let mut loaded = Self::default();
        let (search, key) = (Search::new(versions), local::key(app));
        let echo = env::var("BOITE_ECHO").is_ok_and(|on| on == "1");
        let shipped = SHIPPED.iter().chain(ECHO.iter().filter(|_| echo));
        let shipped = shipped.map(|(name, text)| (None, format!("{name}.json"), text.to_string()));
        let own = local::files(app).map(|(path, text)| (Some(path.clone()), path.to_string_lossy().into_owned(), text));
        for (own, name, text) in shipped.chain(own) {
            let read = file::read(&name, &text).and_then(|file| {
                let Some(other) = loaded.all.iter().find(|provider| provider.id == file.id) else { return Ok(file) };
                let (expected, message) = if other.own.is_none() {
                    (
                        "an id no shipped provider already uses",
                        format!("a shipped provider already owns the id {}", file.id),
                    )
                } else {
                    ("an id no other descriptor uses", format!("the id {} is already loaded", file.id))
                };
                Err(Fault { file: name, field: "id".into(), expected: expected.into(), message })
            });
            match read {
                Ok(file) => {
                    let switch = switches.get(&file.id).copied();
                    let provider = Provider::new(app, own, file, switch, &text, &search, &key);
                    loaded.all.push(Arc::new(provider));
                }
                Err(rejected) => loaded.rejected.push(rejected),
            }
        }
        loaded
    }
}

/// Every agent as the clients see it, and how far its release is.
fn listing(db: &Db, app: &App) -> Result<Listing> {
    let (now, rules) = (app.providers.now.lock().clone(), policy::read());
    let shown = now.all.iter().map(|provider| {
        let block = rules.agent(&provider.id).map(|rule| rules.block(rule));
        let mut here = json!({
            "install": installs::state(db, app, provider)?,
            "enabled": provider.enabled && block.is_none(),
        });
        if let Some(block) = block {
            here["policy"] = json!(block);
        }
        Ok(Json::trusted(merge(provider.shown.text(), &here.to_string())))
    });
    Ok(Listing { loaded: shown.collect::<Result<_>>()?, rejected: now.rejected.clone() })
}

impl Provider {
    /// What a conversation runs on that names no model. `None` while its agent has not said which there are.
    pub fn default_model(&self) -> Option<String> {
        let model = self.models.iter().find(|model| model.default).or(self.models.first())?;
        Some(model.id.clone())
    }

    /// `text` is what `file` was read from.
    fn new(
        app: &App,
        own: Option<PathBuf>,
        mut file: File,
        switch: Option<bool>,
        text: &str,
        search: &Search,
        key: &str,
    ) -> Self {
        let shelf = Shelf::new(&app.dir, &file.id);
        let release = shelf.in_use();
        let folder = release.as_ref().map(|release| shelf.folder(&release.version));
        let places = Places::new(folder.as_deref(), &app.program);
        let mut profile = file.profiles.remove(env::consts::OS).unwrap_or_default();
        profile.install.take_if(|install| !install.runs_here());
        let said: Map<String, Value> = serde_json::from_str(text).expect("it was just read");
        let enabled = switch.unwrap_or(said.get("experimental") != Some(&json!(true)));
        let protocol = serde_json::from_value(json!(file.speaks)).ok();
        // The echo is this program itself, unless its file names another.
        let is_here = file.speaks == "echo" && profile.executable.is_empty();
        let found = if is_here {
            let program = Program { path: app.program.to_string_lossy().into_owned(), script: None };
            Found { program: Some(program), ..Found::default() }
        } else {
            search.find(&profile, &places)
        };
        let script = found.program.iter().filter_map(|program| program.script.clone());
        let args = script.chain(profile.launch.args.iter().cloned()).collect();
        let shown = Json::trusted("{}".into());
        let mut provider =
            Self { file, profile, places, release, own, enabled, protocol, found, args, shown, text: text.into() };
        // A file may hold what only its owner reads. Its digest alone would let a device test guesses of it.
        let revision = token::hash(format!("{key}{}", Value::Object(said.clone())));
        provider.shown = provider.show(said, &revision[..16]);
        provider
    }

    /// What a client receives: the fields of the file that it knows, and how this machine stands.
    fn show(&self, said: Map<String, Value>, revision: &str) -> Json<providers::Provider> {
        let told =
            ["id", "name", "shortName", "protocol", "models", "capabilities", "experimental", "deprecated"].as_slice();
        let mut shown: Map<_, _> = said.into_iter().filter(|(name, _)| told.contains(&name.as_str())).collect();
        let mut here = json!({
            "source": if self.own.is_some() { "user" } else { "shipped" },
            "available": self.found.program.is_some() && self.protocol.is_some(),
            "executable": self.found.program.as_ref().filter(|_| !self.profile.executable.is_empty()).map(Program::shown),
            "login": self.login.as_ref().map_or(json!(false), |login| json!({ "kind": self.login_kind(login) })),
            "alwaysIsolated": self.isolation.always_isolated,
            "titles": self.protocol.is_some_and(Protocol::answers_bare),
            "descriptorRevision": revision,
        });
        if self.auth.optional {
            here["signInOptional"] = json!(true);
        }
        if self.speaks == "acp" && self.steers() {
            here["acpSteering"] = json!(true);
        }
        shown.extend(here.as_object().cloned().unwrap_or_default());
        Json::trusted(Value::Object(shown).to_string())
    }

    /// Whether its agent takes more while it works.
    pub fn steers(&self) -> bool {
        self.protocol.is_some_and(|protocol| protocol != Protocol::Acp) || self.id == "opencode-v2" || self.is("grok")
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

    /// The version of its program, once it is known.
    pub fn version(&self) -> Option<&str> {
        let release = self.release.as_ref().map(|release| &*release.version);
        release.or_else(|| self.found.says())
    }

    /// What has to be started to learn its version.
    fn asks(&self) -> Option<Unsure> {
        let found = self.found.program.clone().map(|program| (program, self.profile.update.version_args.clone()));
        found.or_else(|| self.found.unsure.clone())
    }

    /// Refuses when the administrator of this machine does not want it here.
    pub fn allowed(&self) -> Result<()> {
        let rules = policy::read();
        rules.agent(&self.id).map_or(Ok(()), |rule| Err(rules.refusal_about(rule, &self.id)))
    }

    /// Whether the person, or who runs this machine, wants nothing of it now.
    pub fn is_off(&self) -> bool {
        self.is_on().is_err()
    }

    pub fn is_on(&self) -> Result<()> {
        let (name, rules) = (&self.name, policy::read());
        let mut data = json!({ "providerId": self.id, "disabled": true });
        if let Some(rule) = rules.agent(&self.id) {
            let Block { policy, file } = rules.block(rule);
            (data["policy"], data["file"]) = (json!(policy), json!(file));
            return Err(Error::Away(format!("{name} is {}", rules.blocked(rule)), data));
        }
        if self.enabled {
            return Ok(());
        }
        // The interface looks for these words and says them in its own language.
        let off = format!("{name} is turned off on this machine. Turn it on in Settings > Providers to use it");
        Err(Error::Away(off, data))
    }

    pub fn installed(&self) -> Result<&Program> {
        self.is_on()?;
        if let Some(program) = &self.found.program {
            return Ok(program);
        }
        let away = format!("{} is not installed on this machine", self.name);
        let Some(script) = self.profile.script() else {
            return Err(Error::Away(away + ".", json!({ "providerId": self.id, "executable": null })));
        };
        let script = script.display().to_string();
        let why = format!(
            "{away}: PATH has only the launcher script {script}, which Boite cannot start. Install the agent's own \
             program, or let Boite install it."
        );
        Err(Error::Away(why, json!({ "providerId": self.id, "executable": null, "launcherScript": script })))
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
        // The server of Antigravity brings a Python that looks for them in one place.
        let trusts = self.is("antigravity").then(host::certificates).flatten();
        let trusts = trusts.map(|file| ("SSL_CERT_FILE".into(), Some(file)));
        trusts.into_iter().chain(unset).chain(shared).chain(own).collect()
    }
}
