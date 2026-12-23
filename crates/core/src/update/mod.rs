//! The next Boite of this machine.
//!
//! A [release](release) is downloaded beside the one that runs, checked, and [takes its place](change) by a rename.
//! Agents and terminals belong to the host, which does not notice, and clients come back by themselves. [`state`] says
//! what leads where, and this file does it.

mod change;
mod place;
mod release;
mod state;

pub use change::{explain, run as change};
pub use place::Place;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    policy,
    providers::{bring, updates},
    router::{Ctx, Routes},
    server::Ending,
    settings::experiments::{Build, build},
    store::{self, Db, Tx},
    timers::{self, Timer},
    turns, web,
};
use anyhow::ensure;
use api::{
    Refresh, Time,
    policy::Rule,
    update::{
        Cancel, Changed, Channel, Everything, EverythingParams, Follow, FollowParams, Get, Install, InstallParams,
        Mode, NotStarted, Started, Status,
    },
};
use change::Note;
use hyper::{Request, StatusCode};
use parking_lot::Mutex;
use release::Release;
use serde::{Deserialize, Serialize};
use serde_json::json;
use state::{Event, State};
use std::{env, mem::discriminant, path::Path, pin::pin, sync::LazyLock, time::Duration};
use tokio::{
    sync::watch,
    task::{self, AbortHandle},
    time::timeout,
};

const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// For how long what was found is what there is.
const FRESH: Duration = Duration::from_secs(60);
/// How long an install waits to know better.
const PATIENCE: Duration = Duration::from_secs(10);
const KEPT: &str = "update";

/// What this Boite is called: the release it was installed as, or else what it was built as.
pub static VERSION: LazyLock<String> = LazyLock::new(|| {
    let installed = env::current_exe().ok().and_then(|program| Place::of(&program));
    let built = option_env!("BOITE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    installed.map_or_else(|| built.into(), |place| place.version)
});

pub struct Updates {
    /// Changed only in a change of the journal.
    state: watch::Sender<State>,
    /// The look, or the download, at hand.
    work: Mutex<Option<AbortHandle>>,
    /// Where releases go, and what signs them. `None` for a Boite that somebody else brings.
    source: Option<(Place, Vec<u8>)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    /// The one that the owner chose.
    channel: Option<Channel>,
    checked_at: Option<Time>,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(get);
    routes.write::<Install>(|tx, InstallParams { version }| install(tx, version));
    routes.write::<Cancel>(|tx, _| step(tx, Event::Cancel));
    routes.call::<Follow, _>(follow);
    routes.call::<Everything, _>(everything);
}

impl Updates {
    pub fn new(program: &Path) -> Self {
        let source = Place::of(program).zip(release::key());
        Self { state: watch::Sender::new(State::Idle), work: Mutex::default(), source }
    }

    /// Whether this core is about to end, so that nothing starts any more.
    pub fn is_near(&self) -> bool {
        matches!(*self.state.borrow(), State::Installing(_))
    }
}

/// What a release says of this program, for whoever ships it.
pub fn facts() -> String {
    let facts = json!({
        "version": *VERSION, "target": release::target(), "host": host::PROTOCOL, "journal": [1, store::VERSION],
    });
    facts.to_string()
}

/// What only the tests may set.
fn debug(name: &str) -> Option<String> {
    cfg!(debug_assertions).then(|| env::var(name).ok()).flatten()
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
    if let Some(Note { release, failed: Some(why) }) = note {
        let why = format!("Boite {} did not start, so this one goes on: {why}.", release.install.version);
        log!("{why}");
        app.update.state.send_replace(State::Failed(Some(release), why));
    }
    Ok(())
}

async fn get(Ctx { app, .. }: Ctx, Refresh { refresh }: Refresh) -> Result<Status> {
    if refresh {
        policy::check(Rule::UpdatesServer)?;
        app.write(look)?;
        looked(app).await;
    } else if app.read(|view| is_due(view))? {
        app.write(look)?;
    }
    app.read(|view| status(view, app))
}

/// Until nobody looks any more.
async fn looked(app: &App) {
    let _ = app.update.state.subscribe().wait_for(|state| !matches!(state, State::Checking(_))).await;
}

fn is_due(db: &Db) -> Result<bool> {
    let Kept { checked_at, .. } = db.document(KEPT)?;
    let is_old = checked_at.is_none_or(|last| last + EVERY <= Time::now());
    Ok(is_old && !policy::forbids(Rule::UpdatesServer))
}

/// It is time to look. With nobody there, whoever comes next asks for it.
pub fn due(tx: &mut Tx) -> Result<()> {
    if tx.app.hub.lock().has_clients() && is_due(tx)? { look(tx) } else { Ok(()) }
}

fn look(tx: &mut Tx) -> Result<()> {
    if tx.app.update.source.is_some() { step(tx, Event::Look).map(drop) } else { Ok(()) }
}

fn install(tx: &mut Tx, version: String) -> Result<Status> {
    policy::check(Rule::UpdatesServer)?;
    step(tx, Event::Install(version))
}

async fn follow(Ctx { app, .. }: Ctx, FollowParams { channel, consent }: FollowParams) -> Result<Status> {
    policy::check(Rule::UpdatesServer)?;
    if channel == Channel::Nightly && !consent {
        let data = json!({ "field": "consent", "expected": true });
        return Err(Error::Wrong("Nightly is a build of every day. Confirm that you want it.".into(), data));
    }
    if app.update.source.is_none() {
        refuse!("Boite does not update itself on this machine, so it has no channel to choose.");
    }
    app.write(|tx| {
        let kept: Kept = tx.document(KEPT)?;
        tx.put_document(KEPT, &Kept { channel: Some(channel), ..kept })?;
        step(tx, Event::Follow)
    })?;
    looked(app).await;
    app.read(|view| status(view, app))
}

async fn everything(Ctx { app, .. }: Ctx, params: EverythingParams) -> Result<Started> {
    let (mut agents, mut failed) = (vec![], vec![]);
    for provider_id in params.agents {
        match updates::bring(app, &provider_id) {
            Ok(()) => agents.push(provider_id),
            Err(error) => failed.push(NotStarted { provider_id, message: error.problem().message }),
        }
    }
    let refused = params.server.and_then(|version| app.write(|tx| install(tx, version)).err());
    let server_error = refused.map(|error| error.problem().message);
    Ok(Started { agents, failed, server: app.read(|view| status(view, app))?, server_error })
}

/// The channel of this very build.
fn built() -> Channel {
    if build(&VERSION) == Build::Nightly { Channel::Nightly } else { Channel::Stable }
}

pub fn status(db: &Db, app: &App) -> Result<Status> {
    let Kept { channel, checked_at } = db.document(KEPT)?;
    let Updates { state, source, .. } = &app.update;
    let state = state.borrow().clone();
    let release = state.release();
    Ok(Status {
        mode: if source.is_some() { Mode::Systemd } else { Mode::Manual },
        phase: state.phase(),
        current_version: VERSION.clone(),
        version: release.map(|release| release.install.version.clone()),
        channel: channel.unwrap_or(built()),
        chooses_channel: source.is_some(),
        blocked: release.and_then(Release::blocked),
        published_at: release.map(|release| release.published_at.clone()),
        checked_at,
        received: if let State::Downloading(_, received) = state { received } else { 0 },
        total: release.map(|release| release.install.archive_bytes),
        error: if let State::Failed(_, why) = &state { Some(why.clone()) } else { None },
    })
}

/// Goes where `event` leads, begins what is to be done there, and tells the clients.
fn step(tx: &mut Tx, event: Event) -> Result<Status> {
    let app = tx.app;
    let before = app.update.state.borrow().clone();
    let is_other = matches!(event, Event::Follow);
    let after = state::next(before.clone(), event)?;
    if is_other || discriminant(&before) != discriminant(&after) {
        let mut kept: Kept = tx.document(KEPT)?;
        let work = match &after {
            State::Checking(_) => {
                timers::set(tx, &Timer::Release, tx.now + EVERY)?;
                Some(tokio::spawn(check(app, kept.channel.unwrap_or(built()))).abort_handle())
            }
            State::Downloading(release, _) => Some(tokio::spawn(bring_in(app, release.clone())).abort_handle()),
            // The same work goes on.
            State::Waiting(_) => app.update.work.lock().take(),
            State::Installing(release) => {
                Note { release: release.clone(), failed: None }.write(&app.dir)?;
                tx.then(|app| app.ending.send_modify(|ending| *ending = Some(Ending::Update)));
                None
            }
            State::Idle | State::Current | State::Available(_) | State::Blocked(_) | State::Failed(..) => None,
        };
        if matches!(before, State::Checking(_)) && !is_other {
            kept.checked_at = Some(tx.now);
            tx.put_document(KEPT, &kept)?;
        }
        let mut at_hand = app.update.work.lock();
        if let Some(over) = at_hand.take() {
            over.abort();
        }
        *at_hand = work;
    }
    app.update.state.send_replace(after);
    let status = status(tx, app)?;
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

async fn check(app: &'static App, channel: Channel) {
    let Some((_, key)) = &app.update.source else { return };
    say(
        app,
        match newest(channel, key).await {
            Ok(found) => Event::Found(found.map(Box::new)),
            Err(error) => Event::Unknown(format!("Boite could not learn which release is its last: {error:#}.")),
        },
    );
}

/// What a channel offers to this Boite.
async fn newest(channel: Channel, key: &[u8]) -> anyhow::Result<Option<Release>> {
    let address = release::address(channel);
    let answer = web::send(Request::get(&address).body(vec![])?).await?;
    if answer.status() == StatusCode::NOT_FOUND {
        // Nothing was shipped yet.
        return Ok(None);
    }
    ensure!(answer.status() == StatusCode::OK, "{address} answers {}", answer.status());
    let release = release::read(str::from_utf8(answer.body())?, key, channel)?;
    Ok(Some(release).filter(|release| release.is_news(channel == built())))
}

/// What to bring once the owner asked for `offered`. A channel moves on, and a Boite that finds the next one right after
/// it began again stops twice.
async fn last(app: &'static App, offered: Release, key: &[u8]) -> Result<Release> {
    let Kept { channel, checked_at } = app.read(|view| view.document(KEPT))?;
    if checked_at.is_some_and(|last| Time::now() - last < FRESH) {
        return Ok(offered);
    }
    let found = timeout(PATIENCE, newest(channel.unwrap_or(built()), key)).await.map_err(Into::into).flatten();
    let found = found.unwrap_or_else(|error| {
        log!("whether there is a newer Boite: {error:#}");
        None
    });
    let release = offered.clone().or_newer(found);
    if release != offered {
        say(app, Event::Newer(release.clone().into()));
    }
    Ok(release)
}

/// Downloads a release, or a newer one, then waits until it can take over.
async fn bring_in(app: &'static App, offered: Release) {
    let Some((place, key)) = &app.update.source else { return };
    let brought = async {
        let release = last(app, offered, key).await?;
        let (install, shelf) = (&release.install, place.releases());
        // What the update before this one left.
        shelf.clear(&[place.releases().folder(&place.version).to_string_lossy().into()]);
        let part = shelf.part(&install.sha256)?;
        bring::check_room("Boite", install, &part)?;
        bring::download("Boite", install, &part, |received| say(app, Event::Received(received))).await?;
        bring::check("Boite", install, &part).await?;
        bring::shelve(shelf, install.clone(), &part).await?;
        say(app, Event::Ready);
        rest(app, release.host).await
    };
    if let Err(error) = brought.await {
        let why = match error {
            Error::Internal(error) => format!("Boite could not be updated: {error:#}. Try again."),
            other => other.problem().message,
        };
        say(app, Event::Broke(why));
    }
}

/// Waits until nothing would be cut off, and lets the next one take over in the same breath.
async fn rest(app: &'static App, host: u32) -> Result<()> {
    loop {
        // Before looking, so that what ends right after is heard.
        let mut ended = pin!(app.providers.ended.notified());
        ended.as_mut().enable();
        // The host outlives the core with all it runs, unless the next one speaks to another kind.
        let stays = host == host::PROTOCOL;
        let is_quiet = updates::are_done(app) && (stays || app.terminals.are_closed());
        let is_over = app.write(|tx| {
            let is_over = is_quiet && (stays || turns::is_quiet(tx)?);
            if is_over { step(tx, Event::Quiet).map(|_| true) } else { Ok(false) }
        })?;
        if is_over {
            return Ok(());
        }
        ended.await;
    }
}
