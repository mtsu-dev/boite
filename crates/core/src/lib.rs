//! The core of Boite: what it knows, what it does, and what it tells its clients.
//!
//! A client calls a method. The [`router`] hands it to the function of its domain, which reads the journal through a
//! [`View`](store::View) or changes it through a [`Tx`](store::Tx). What a change says to the clients goes through
//! the [`hub`] when it commits. Agents run in the `host` process, and [`turns`] follows them.
//!
//! The map of the whole and the rules of the house: `docs/internals/rust.md`.

mod accounts;
mod agent;
mod announcements;
mod artifacts;
mod aside;
mod ask;
mod asks;
mod attachments;
mod awake;
mod background;
mod bounds;
mod brain;
mod browser;
mod checkpoints;
mod contacts;
mod context;
mod council;
mod designs;
mod desktop;
mod devices;
mod diagnostics;
mod disk;
mod drafts;
mod edits;
mod errand;
mod error;
mod files;
mod find;
mod gateway;
mod git;
mod goals;
mod group;
pub mod guide;
mod hooks;
mod hub;
mod icons;
pub mod import;
mod incidents;
mod incognito;
mod journal;
mod keybindings;
mod keys;
mod letters;
mod limits;
mod logs;
mod markup;
mod mcp;
mod memory;
mod messages;
mod mobiles;
mod mochis;
mod moves;
pub mod opencode;
mod origin;
mod outside;
mod panel;
mod panel_apps;
mod plugins;
mod policy;
mod presence;
mod prices;
mod processes;
mod projects;
mod protected;
mod providers;
mod pulls;
mod push;
mod references;
mod requests;
mod resources;
mod root;
mod router;
mod search;
mod secrets;
pub mod server;
mod settings;
mod shared;
mod skills;
mod snapshot;
mod snooze;
mod speech;
mod steps;
mod stirred;
mod store;
mod stub;
mod talk;
pub mod tasks;
mod team;
mod telemetry;
mod terminals;
mod threads;
mod tickets;
mod timers;
mod titles;
mod todos;
mod token;
mod transcripts;
mod turns;
pub mod update;
mod usage;
mod veil;
mod waits;
mod wakes;
pub mod web;
mod whips;
mod windows;
mod words;
mod workflows;
mod worktrees;

pub use browser::{download_name, refusal as browser_refusal};
pub use plugins::{NAMED as COMMAND_NAMED, is_name as is_command_name};
pub use settings::experiments::has as has_experiment;

use accounts::logins::Logins;
use api::{RequestId, ThreadId, announcements::Section, git::GitStatus, messages::Decision};
use awake::Wake;
use devices::Door;
use error::{Error, Result};
use find::Names;
use host::{Host, Status};
use hub::Hub;
use import::{Coming, Import};
use keys::Keys;
use parking_lot::Mutex;
use prices::Prices;
use providers::Providers;
use router::{Caller, Routes};
use server::Reach;
use settings::{apps::Apps, experiments::Desktop};
use shared::{Shared, Turnstile};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use stirred::Stirred;
use store::Store;
use tickets::Tickets;
use tokio::sync::{Notify, oneshot, watch};
use turns::Sessions;

/// The core. There is one a process, it lives as long as the process does, and everything borrows it.
pub struct App {
    /// The data folder.
    pub dir: PathBuf,
    /// This very program, which also is the host and the test agent.
    program: PathBuf,
    /// Where it listens, for the agents of this machine.
    url: String,
    /// What the owner proves who they are with.
    token: String,
    /// Which of the Boites of this machine it is.
    channel: String,
    store: Store,
    /// What was said before this core was here, and is not here yet.
    coming: Coming,
    keys: Keys,
    contacts: contacts::Live,
    group: group::Live,
    keybindings: keybindings::Told,
    hub: Hub,
    door: Mutex<Door>,
    reach: Reach,
    host: Host,
    routes: Routes,
    providers: Providers,
    /// What the clients were told of the administrator's rules.
    policy: Mutex<policy::Rules>,
    prices: Prices,
    /// What the [chat apps](presence) of this machine are told.
    presence: presence::Presence,
    /// Whether agents work, and what then holds the machine back from its sleep.
    wake: Wake,
    logins: Mutex<Logins>,
    watched: resources::Watched,
    errands: errand::Accounts,
    /// Accounts whose agent is asked who they are.
    checks: accounts::identity::Checks,
    /// What was last told of the things that an account of its own does not [share](accounts::share).
    missed: Mutex<HashMap<PathBuf, Vec<String>>>,
    /// What came of the person's [hooks].
    hooks: hooks::Ledger,
    /// Accounts, and gateways, that are being asked what is left of their plans.
    limits: limits::Asking,
    pools: gateway::quotas::Asking,
    desktop: Mutex<Desktop>,
    apps: Mutex<Apps>,
    sessions: Mutex<Sessions>,
    /// Who waits for a card of [Boite itself](asks::own).
    approvals: Mutex<HashMap<RequestId, oneshot::Sender<Decision>>>,
    /// The conversations on a screen, whose agents are [ready](turns::show).
    ahead: Mutex<turns::Ahead>,
    /// Those that are [compacted](turns::Copies) while their conversations go on.
    copies: turns::Copies,
    tickets: Mutex<Tickets>,
    designs: designs::Designs,
    panel_apps: panel_apps::Live,
    blocks: Mutex<artifacts::views::Blocks>,
    previews: Mutex<artifacts::previews::Previews>,
    /// The state of a repository and the files of a project, for as long as somebody asks.
    statuses: Shared<PathBuf, GitStatus>,
    names: Shared<PathBuf, Arc<Names>>,
    disks: projects::Disks,
    /// What GitHub said last.
    pulls: pulls::Kept,
    /// Whoever writes to a repository takes its turn.
    repositories: Turnstile,
    worktrees: worktrees::State,
    /// Logins of this machine are being given to a gateway.
    handing: tokio::sync::Mutex<()>,
    /// Conversations being made, by the name of what asked for them.
    creating: Turnstile<String>,
    ready: drafts::ready::Ready,
    prepared: Mutex<HashMap<ThreadId, turns::Prepared>>,
    asides: Mutex<aside::Asides>,
    /// Where what others ask for runs.
    protected: protected::Rooms,
    brain: brain::Brain,
    /// The agents that wait for a letter in a command.
    waiting: Mutex<Vec<talk::Waiting>>,
    /// The conversations whose [name](titles) is being written.
    naming: Mutex<HashSet<(ThreadId, bool)>>,
    /// The notes of versions that a model says in another language.
    translating: Shared<String, Vec<Section>>,
    /// Rung when a [timer](timers) is set.
    timers: Notify,
    /// Rung when there is something to [notify](push) of, or fewer eyes on a conversation.
    news: Notify,
    /// Rung when a [team](team) did something.
    stirred: Stirred,
    terminals: terminals::Terminals,
    root: root::Answers,
    secrets: secrets::Secrets,
    speech: speech::Speech,
    mcp: mcp::Mcp,
    remote_calls: mochis::remote::Calls,
    /// The webhooks that are being read, and the files that a trigger watches.
    readers: mochis::triggers::webhook::Readers,
    watches: mochis::triggers::files::Watches,
    mail: mochis::mail::Live,
    browsers: browser::Browsers,
    windows: windows::Windows,
    mobiles: mobiles::Mobiles,
    desktops: desktop::Desktops,
    /// What becomes of the [old conversations](transcripts).
    packing: Mutex<api::transcripts::Progress>,
    /// Set once the core has to end.
    ending: watch::Sender<Option<server::Ending>>,
    update: update::Updates,
    telemetry: telemetry::Telemetry,
    plugins: plugins::Plugins,
    /// Files that are still coming, by the id of their upload.
    incoming: Mutex<HashMap<String, attachments::Incoming>>,
}

impl App {
    /// Opens the data folder `dir` and takes back whatever still runs from before. What the Boite of the folder
    /// `import` knows comes in too.
    pub async fn open(
        dir: &Path,
        program: &Path,
        (url, token): (String, String),
        channel: String,
        import: Option<Import<'_>>,
    ) -> anyhow::Result<&'static Self> {
        let store = Store::open(&dir.join("boite.db")).map_err(Error::into_anyhow)?;
        // Whoever knows this core by its key would not know it by another.
        let known = "SELECT 1 FROM sessions UNION ALL SELECT 1 FROM documents WHERE id = 'group' AND data <> 'null'";
        let here = store.reader().map_err(Error::into_anyhow)?;
        let is_known = here.one::<i64>(known, []).map_err(Error::into_anyhow)?.is_some();
        let before = import.map(|import| import::keys(import, &here, is_known)).transpose()?.flatten();
        drop(here);
        let keys = Keys::load(dir, before, is_known)?;
        let (host, survivors) = Host::hold(dir, program).await?;
        let telemetry = telemetry::Telemetry::new(dir, &update::VERSION).map_err(Error::into_anyhow)?;
        let app: &'static Self = Box::leak(Box::new(Self {
            dir: dir.into(),
            program: program.into(),
            url,
            token,
            channel,
            store,
            coming: Coming::default(),
            keys,
            contacts: contacts::Live::default(),
            group: group::Live::default(),
            keybindings: keybindings::Told::default(),
            hub: Hub::default(),
            door: Mutex::default(),
            reach: Reach::default(),
            host,
            routes: routes(),
            providers: Providers::default(),
            policy: Mutex::new(policy::read()),
            prices: Prices::default(),
            presence: presence::Presence::default(),
            wake: Wake::default(),
            logins: Mutex::default(),
            watched: resources::Watched::default(),
            errands: errand::Accounts::default(),
            checks: accounts::identity::Checks::default(),
            missed: Mutex::default(),
            desktop: Mutex::default(),
            apps: Mutex::default(),
            sessions: Mutex::default(),
            approvals: Mutex::default(),
            ahead: Mutex::default(),
            copies: turns::Copies::default(),
            tickets: Mutex::default(),
            hooks: hooks::Ledger::default(),
            limits: limits::Asking::default(),
            pools: gateway::quotas::Asking::default(),
            designs: Mutex::default(),
            panel_apps: panel_apps::Live::default(),
            blocks: Mutex::default(),
            previews: Mutex::default(),
            statuses: Shared::default(),
            names: Shared::default(),
            disks: projects::Disks::default(),
            pulls: pulls::Kept::default(),
            repositories: Turnstile::default(),
            worktrees: worktrees::State::default(),
            handing: tokio::sync::Mutex::default(),
            creating: Turnstile::default(),
            ready: drafts::ready::Ready::default(),
            prepared: Mutex::default(),
            asides: Mutex::default(),
            protected: protected::Rooms::default(),
            brain: brain::Brain::default(),
            waiting: Mutex::default(),
            naming: Mutex::default(),
            translating: Shared::default(),
            timers: Notify::new(),
            news: Notify::new(),
            stirred: Stirred::default(),
            terminals: terminals::Terminals::default(),
            root: root::Answers::default(),
            secrets: secrets::Secrets::default(),
            speech: speech::Speech::default(),
            mcp: mcp::Mcp::default(),
            remote_calls: Mutex::default(),
            readers: mochis::triggers::webhook::Readers::default(),
            watches: Mutex::default(),
            mail: mochis::mail::Live::default(),
            browsers: browser::Browsers::default(),
            windows: windows::Windows::default(),
            mobiles: mobiles::Mobiles::default(),
            desktops: desktop::Desktops::default(),
            ending: watch::Sender::new(None),
            update: update::Updates::new(program, dir),
            telemetry,
            plugins: plugins::Plugins::default(),
            incoming: Mutex::default(),
            packing: Mutex::default(),
        }));
        app.start(import, survivors).map_err(Error::into_anyhow)?;
        Ok(app)
    }

    /// Goes on with what still runs from before, and with all that nobody asks for.
    fn start(&'static self, import: Option<Import<'_>>, survivors: Vec<Status>) -> Result<()> {
        logs::start(self)?;
        attachments::start(self);
        mcp::start(self)?;
        speech::open(self);
        // Its accounts first: an agent that has one needs no other.
        let old = import::open(self, import)?;
        providers::installs::settle(&self.dir);
        providers::reload(self)?;
        bounds::start(self)?;
        accounts::start(self)?;
        let survivors = terminals::recover(self, survivors)?;
        let survivors = desktop::recover(self, survivors)?;
        let survivors = plugins::recover(self, survivors)?;
        let survivors = providers::updates::recover(self, survivors)?;
        asks::always::start(self)?;
        root::start(self)?;
        protected::start(self);
        turns::recover(self, survivors)?;
        agent::distrust(self)?;
        secrets::recover(self)?;
        windows::recover(self)?;
        drafts::start(self)?;
        providers::tidy(self);
        providers::updates::start(self)?;
        incognito::sweep(self);
        threads::sweep(self)?;
        titles::recover(self)?;
        resources::start(self);
        awake::start(self);
        keybindings::start(self);
        policy::start(self);
        brain::start(self)?;
        push::start(self);
        team::recover(self)?;
        team::sweep(self)?;
        group::start(self)?;
        contacts::start(self)?;
        moves::start(self)?;
        mochis::start(self)?;
        worktrees::start(self)?;
        timers::start(self)?;
        plugins::start(self);
        panel_apps::start(self);
        mochis::triggers::files::follow(self);
        telemetry::start(self);
        mochis::mail::start(self)?;
        import::start(self, old)
    }
}

/// Every method, by domain.
fn routes() -> Routes {
    let mut routes = Routes::default();
    accounts::routes(&mut routes);
    agent::routes(&mut routes);
    announcements::routes(&mut routes);
    artifacts::routes(&mut routes);
    aside::routes(&mut routes);
    asks::routes(&mut routes);
    attachments::routes(&mut routes);
    awake::routes(&mut routes);
    brain::routes(&mut routes);
    browser::routes(&mut routes);
    contacts::routes(&mut routes);
    council::routes(&mut routes);
    designs::routes(&mut routes);
    panel_apps::routes(&mut routes);
    desktop::routes(&mut routes);
    devices::routes(&mut routes);
    devices::tailscale::routes(&mut routes);
    devices::firewall::routes(&mut routes);
    presence::routes(&mut routes);
    diagnostics::routes(&mut routes);
    drafts::routes(&mut routes);
    files::routes(&mut routes);
    gateway::routes(&mut routes);
    git::routes(&mut routes);
    goals::routes(&mut routes);
    group::routes(&mut routes);
    hooks::routes(&mut routes);
    incidents::routes(&mut routes);
    journal::routes(&mut routes);
    keybindings::routes(&mut routes);
    limits::routes(&mut routes);
    mcp::routes(&mut routes);
    messages::routes(&mut routes);
    mobiles::routes(&mut routes);
    mochis::routes(&mut routes);
    moves::routes(&mut routes);
    outside::routes(&mut routes);
    panel::routes(&mut routes);
    plugins::routes(&mut routes);
    policy::routes(&mut routes);
    processes::routes(&mut routes);
    projects::routes(&mut routes);
    providers::routes(&mut routes);
    pulls::routes(&mut routes);
    push::routes(&mut routes);
    resources::routes(&mut routes);
    search::routes(&mut routes);
    secrets::routes(&mut routes);
    server::routes(&mut routes);
    settings::routes(&mut routes);
    speech::routes(&mut routes);
    steps::routes(&mut routes);
    tasks::routes(&mut routes);
    talk::routes(&mut routes);
    team::routes(&mut routes);
    telemetry::routes(&mut routes);
    terminals::routes(&mut routes);
    transcripts::routes(&mut routes);
    threads::routes(&mut routes);
    todos::routes(&mut routes);
    turns::routes(&mut routes);
    update::routes(&mut routes);
    usage::routes(&mut routes);
    wakes::routes(&mut routes);
    whips::routes(&mut routes);
    windows::routes(&mut routes);
    workflows::routes(&mut routes);
    worktrees::routes(&mut routes);
    routes
}
