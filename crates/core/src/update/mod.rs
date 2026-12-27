//! The next Boite of this machine.
//!
//! [Where this one is](place) says who brings it. In the folder of a server this one does: a [release](release) is
//! downloaded beside it, checked, and [takes its place](change). Agents and terminals belong to the host, which does not
//! notice, and clients come back by themselves. [`state`] says what leads where, and [`work`] is what takes a while.

mod change;
mod channel;
mod phone;
mod place;
mod release;
mod sign;
mod state;
mod window;
mod work;

pub use change::{begin, give_up, run as change, try_out};
pub use release::{JOURNAL, PROCESSOR};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    policy,
    providers::updates,
    router::{Ctx, Routes, in_turn},
    store::Tx,
    timers::{self, Timer},
};
use api::{
    Refresh, Time,
    policy::{Rule, UpdateRule},
    update::{
        AppStatus, Cancel, Changed, Channel, Everything, EverythingParams, Follow, FollowParams, Get, GetApp, Install,
        InstallParams, MoveInstall, Moved, NotStarted, PendingMove, Report, Started, Status,
    },
};
use change::Note;
use channel::Chosen;
use parking_lot::Mutex;
use place::{About, Place};
use release::Release;
use state::{Event, State};
use std::{env, mem::discriminant, path::Path, sync::LazyLock, time::Duration};
use tokio::{
    sync::watch,
    task::{self, AbortHandle},
};

const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// The first look, once a start is over.
const SOON: Duration = Duration::from_secs(8);

/// What this Boite is called. A program of the tests is called what the folder says that it is in.
pub static VERSION: LazyLock<String> = LazyLock::new(|| {
    let program = env::current_exe().ok().filter(|_| cfg!(debug_assertions));
    let said = program.and_then(|program| About::read(program.parent()?));
    said.map_or_else(|| option_env!("BOITE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")).into(), |about| about.version)
});

/// Whether the core of `dir` is that of a server, a phone or a container. What brings it another version, or looks after
/// it, only knows what it answers.
pub fn is_server(program: &Path, dir: &Path) -> bool {
    !matches!(Place::of(program, dir), Ok(Place::Elsewhere))
}

pub struct Updates {
    /// Changed only in a change of the journal.
    state: watch::Sender<State>,
    /// The look, or the download, at hand.
    work: Mutex<Option<AbortHandle>>,
    place: Place,
    chosen: Mutex<Chosen>,
    moved: Mutex<Option<Moved>>,
    checked_at: Mutex<Option<Time>>,
    window: window::Window,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(get);
    routes.write::<Install>(|tx, InstallParams { version }| install(tx, version));
    routes.write::<Cancel>(|tx, _| step(tx, Event::Cancel));
    routes.call::<Follow, _>(follow);
    routes.call::<Everything, _>(everything);
    routes.call::<Report, _>(|ctx, asked| in_turn(window::report(ctx, asked)));
    routes.call::<GetApp, _>(window::get);
}

impl Updates {
    pub fn new(program: &Path, dir: &Path) -> Self {
        let (place, state) = match Place::of(program, dir) {
            Ok(place) => (place, State::Idle),
            Err(error) => (Place::Elsewhere, State::Failed(None, format!("{error:#}."))),
        };
        let channel = if let Place::Phone(phone) = &place { phone.channel() } else { channel::of(&VERSION) };
        Self {
            state: watch::Sender::new(state),
            work: Mutex::default(),
            place,
            chosen: Mutex::new(Chosen { channel, ..Chosen::default() }),
            moved: Mutex::default(),
            checked_at: Mutex::default(),
            window: window::Window::default(),
        }
    }

    /// Whether this core is about to end, so that nothing starts any more.
    pub fn is_near(&self) -> bool {
        matches!(*self.state.borrow(), State::Installing(_))
    }

    /// What the desktop app said last of its own updates.
    pub fn of_app(&self) -> Option<AppStatus> {
        self.window.status()
    }

    /// Whether there is anything to look for: somebody else looks after the others.
    fn looks(&self) -> bool {
        matches!(self.place, Place::Folder(_) | Place::Phone(_))
    }
}

/// What only the tests may set.
pub fn debug(name: &str) -> Option<String> {
    cfg!(debug_assertions).then(|| env::var(name).ok()).flatten()
}

fn debug_time(name: &str, usual: Duration) -> Duration {
    debug(name).and_then(|ms| ms.parse().ok()).map_or(usual, Duration::from_millis)
}

/// This core stays. It is told apart from here on from one that only tries to.
pub fn settle(app: &'static App) -> Result<()> {
    let note = Note::read(&app.dir).unwrap_or_else(|error| {
        log!("the note of an update: {error:#}");
        None
    });
    Note::take(&app.dir)?;
    app.store.keep()?;
    app.host.begin();
    let updates = &app.update;
    if let Some(Note { release, failed: Some(why), .. }) = note {
        let why = format!("Boite {} did not start, so this one goes on: {why}.", release.version);
        log!("{why}");
        updates.state.send_replace(State::Failed(Some(release), why));
    }
    match &updates.place {
        Place::Folder(folder) => {
            *updates.chosen.lock() = channel::settle(&app.dir, &VERSION);
            *updates.moved.lock() = channel::moved(&app.dir);
            folder.clear();
        }
        Place::Phone(_) => hear(app)?,
        Place::Image | Place::Elsewhere => return Ok(()),
    }
    app.write(|tx| timers::set(tx, &Timer::Release, tx.now + debug_time("BOITE_UPDATE_SOON", SOON)))
}

/// What the app of a phone says of the last update, while no other one is under way.
fn hear(app: &'static App) -> Result<()> {
    let updates = &app.update;
    let Place::Phone(phone) = &updates.place else { return Ok(()) };
    app.write(|tx| {
        let state = updates.state.borrow().clone();
        if !matches!(state, State::Idle | State::Current | State::Available(_) | State::Blocked(_) | State::Failed(..))
        {
            return Ok(());
        }
        let offered = state.release().cloned();
        let next = match phone.outcome(&app.dir) {
            Some(Some(why)) => State::Failed(offered, why),
            Some(None) if matches!(state, State::Failed(..)) => offered.map_or(State::Idle, State::Available),
            _ => return Ok(()),
        };
        updates.state.send_replace(next);
        tx.emit(&Changed(status(app)));
        Ok(())
    })
}

async fn get(Ctx { app, .. }: Ctx, Refresh { refresh }: Refresh) -> Result<Status> {
    hear(app)?;
    if refresh {
        policy::check(Rule::UpdatesServer)?;
        app.write(look)?;
        looked(app).await;
    }
    Ok(status(app))
}

/// Until nobody looks any more.
async fn looked(app: &App) {
    let _ = app.update.state.subscribe().wait_for(|state| !matches!(state, State::Checking(_))).await;
}

/// It is time to look. A Boite that left Nightly by itself installs what it finds.
pub fn due(tx: &mut Tx) -> Result<()> {
    timers::set(tx, &Timer::Release, tx.now + EVERY)?;
    if policy::forbids(Rule::UpdatesServer) {
        return Ok(());
    }
    look(tx)?;
    tx.then(|app| {
        host::task::spawn(async {
            looked(app).await;
            let Status { version, pending_move, .. } = status(app);
            let Some((version, PendingMove { install: MoveInstall::Auto, .. })) = version.zip(pending_move) else {
                return;
            };
            log!(Info, "installing {version}: this server moved to Release from {}", *VERSION);
            if let Err(error) = app.write(|tx| install(tx, version)) {
                log!("the move to Release: {error:?}");
            }
        });
    });
    Ok(())
}

fn look(tx: &mut Tx) -> Result<()> {
    if let Place::Folder(folder) = &tx.app.update.place {
        folder.drop_copies();
    }
    if tx.app.update.looks() { step(tx, Event::Look).map(drop) } else { Ok(()) }
}

fn install(tx: &mut Tx, version: String) -> Result<Status> {
    policy::check(Rule::UpdatesServer)?;
    step(tx, Event::Install(version))
}

async fn follow(Ctx { app, .. }: Ctx, FollowParams { channel, consent }: FollowParams) -> Result<Status> {
    if channel == Channel::Nightly && !consent {
        let why = "consent: expected true, given once the owner confirms Switch to Nightly";
        return Err(Error::Invalid(why.into()));
    }
    policy::check(Rule::UpdatesServer)?;
    match app.update.place {
        Place::Folder(_) => {}
        Place::Phone(_) => refuse!(
            { "says": "channel-app" },
            "This Boite follows the channel that the Boite Server app is set to. Change it there."
        ),
        Place::Image => refuse!(
            { "says": "channel-container" },
            "This Boite is in a container, which follows its image: pull the nightly or the latest one."
        ),
        Place::Elsewhere => refuse!(
            { "says": "channel-systemd" },
            "Only a server that a systemd user service runs keeps a channel. This Boite follows its own build."
        ),
    }
    app.write(|tx| {
        let status = step(tx, Event::Follow(channel))?;
        log!(Info, "updates follow {:?} from now on", status.channel);
        Ok(())
    })?;
    looked(app).await;
    Ok(status(app))
}

async fn everything(Ctx { app, .. }: Ctx, params: EverythingParams) -> Result<Started> {
    let asked = [
        (Rule::UpdatesAgents, !params.agents.is_empty()),
        (Rule::UpdatesServer, params.server.is_some()),
        (Rule::UpdatesApp, params.app.is_some()),
    ];
    asked.into_iter().filter(|(_, asked)| *asked).try_for_each(|(rule, _)| policy::check(rule))?;
    let (mut agents, mut failed) = (vec![], vec![]);
    for provider_id in params.agents {
        match updates::bring(app, &provider_id).await {
            Ok(()) => agents.push(provider_id),
            Err(error) => failed.push(NotStarted { provider_id, message: error.problem().message }),
        }
    }
    let refused = params.server.and_then(|version| app.write(|tx| install(tx, version)).err());
    let app_error = params.app.as_deref().and_then(|version| app.update.window.refusal(version));
    if let Some(version) = params.app.filter(|_| app_error.is_none()) {
        host::task::spawn(window::ask(app, version));
    }
    Ok(Started {
        agents,
        failed,
        server: status(app),
        server_error: refused.map(|error| error.problem().message),
        app: app.update.window.status(),
        app_error,
    })
}

pub fn status(app: &App) -> Status {
    let updates = &app.update;
    let (state, chosen) = (updates.state.borrow().clone(), updates.chosen.lock().clone());
    let release = state.release();
    let (received, total) = if let State::Downloading(_, far) = state { far } else { (0, 0) };
    let pending_move = chosen.moving.map(|moved| {
        let can_follow = matches!(&state, State::Available(release) if release.keeps_channel);
        let is_held = policy::read().update(Rule::UpdatesServer) == Some(UpdateRule::Check);
        let install = match (can_follow, is_held) {
            (false, _) => MoveInstall::Waits,
            (true, true) => MoveInstall::Held,
            (true, false) => MoveInstall::Auto,
        };
        PendingMove { moved, install }
    });
    Status {
        mode: updates.place.mode(),
        phase: state.phase(),
        current_version: VERSION.clone(),
        version: release.map(|release| release.version.clone()),
        channel: chosen.channel,
        chooses_channel: matches!(updates.place, Place::Folder(_)),
        moved_to_release: updates.moved.lock().clone(),
        pending_move,
        blocked: release.filter(|_| matches!(state, State::Blocked(_))).and_then(Release::blocked),
        published_at: release.map(|release| release.published_at.clone()).filter(|at| !at.is_empty()),
        checked_at: *updates.checked_at.lock(),
        received,
        total: (total > 0).then_some(total),
        error: if let State::Failed(_, why) = &state { Some(why.clone()) } else { None },
    }
}

/// Goes where `event` leads, begins what is to be done there, and tells the clients.
fn step(tx: &mut Tx, event: Event) -> Result<Status> {
    let app = tx.app;
    let updates = &app.update;
    let before = updates.state.borrow().clone();
    let other = if let Event::Follow(channel) = event { Some(channel) } else { None };
    let after = state::next(before.clone(), event)?;
    if let Some(channel) = other {
        let mut chosen = updates.chosen.lock();
        *chosen = channel::choose(&app.dir, channel, &chosen, &VERSION)?;
    }
    if other.is_some() || discriminant(&before) != discriminant(&after) {
        let work = match &after {
            State::Checking(_) => {
                Some(host::task::spawn(work::check(app, updates.chosen.lock().channel)).abort_handle())
            }
            State::Downloading(release, _) => {
                Some(host::task::spawn(work::bring_in(app, release.clone())).abort_handle())
            }
            // The same work goes on.
            State::Waiting(_) => updates.work.lock().take(),
            _ => None,
        };
        if matches!(before, State::Checking(_)) && other.is_none() {
            *updates.checked_at.lock() = Some(tx.now);
            if let Place::Phone(phone) = &updates.place {
                updates.chosen.lock().channel = phone.channel();
            }
        }
        if !matches!(after, State::Checking(_) | State::Current) {
            let version = after.release().map_or("", |release| &release.version);
            let why = if let State::Failed(_, why) = &after { why } else { "" };
            log!(Info, "update of Boite: {:?} {version} {why}", after.phase());
        }
        let mut at_hand = updates.work.lock();
        if let Some(over) = at_hand.take() {
            over.abort();
        }
        *at_hand = work;
    }
    updates.state.send_replace(after);
    let status = status(app);
    tx.emit(&Changed(status.clone()));
    Ok(status)
}

/// What the work at hand has to say. One that was given up says nothing any more.
fn say(app: &'static App, event: Event) {
    let said = app.write(|tx| {
        let is_at_hand = app.update.work.lock().as_ref().is_some_and(|work| Some(work.id()) == task::try_id());
        if is_at_hand { step(tx, event).map(drop) } else { Ok(()) }
    });
    if let Err(error) = said {
        log!("the update of Boite: {error:?}");
    }
}
