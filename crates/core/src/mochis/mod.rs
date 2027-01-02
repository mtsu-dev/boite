//! Mochis: agents with a name, a memory and habits, each in one conversation that never ends.
//!
//! A mochi is a row: its [profile](profile), its session, its settings. Its memory is a [folder](folder) of plain files
//! that its person may edit: they are read when they are needed and never copied here. Its conversation is one like any
//! other, whose agent is [told](told) who it is.
//!
//! All that wakes it is a [fact](wakes): a line of text that begins a turn, or that waits for the next one. A
//! [routine](routines) is a timer that tells it one, and a conversation of its [desk](desk) that ends tells it
//! another. Where a turn of its own is over, [`ended`](wakes::ended) says what comes of it.

pub mod afar;
mod again;
mod allowed;
mod alone;
mod apart;
pub mod away;
mod builtin;
mod cards;
mod changed;
mod checks;
mod copies;
mod decisions;
mod desk;
mod domains;
mod facts;
mod folder;
mod followed;
pub mod former;
mod given;
mod guide;
mod held;
mod household;
pub mod mail;
mod memory;
mod merge;
pub mod moved;
mod notebooks;
mod notes;
mod open;
mod pass;
mod pictures;
mod profile;
mod quiet;
mod quotes;
mod refused;
pub mod remote;
mod report;
mod resident;
mod rewrite;
mod routines;
mod runs;
mod schedule;
mod session;
mod settings;
mod shelf;
mod state;
mod task;
mod tidy;
mod told;
pub mod triggers;
mod view;
mod wakes;

pub use again::again;
pub use allowed::{check as check_route, check_pick, check_turn, may_run, may_run_afar};
pub use alone::said_go;
pub use builtin::{ensure, operator};
pub use cards::{approved, declined};
pub use changed::changed as changed_there;
pub use decisions::{ask as decide, decided};
pub use desk::{
    answered, asked, began, bring_back as back_on_desks, pull_moved, put_away as leave_desks, silence, wants_permission,
};
pub use facts::{Fact, hears, taken_up, tell, untell, untold};
pub use given::{End, over as goal_over, put_away};
pub use guide::guide;
pub use held::{Source, holds, is_held};
pub use household::{live_in, revoke, uses};
pub use merge::absent;
pub use pass::{GUIDE as PASS, ended as pass_ended, late, refuse_call};
pub use pictures::put as put_picture;
pub use profile::{archive, set_limits};
pub use refused::{due as model_due, refuse as refused};
pub use resident::closed;
pub use routines::due;
pub use settings::outcome;
pub use tidy::night;
pub use told::{before_prompt, compacted, forget};
pub use wakes::{consider, consider_all, remark};

use household::{Household, household, put_household, root};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    providers,
    router::Routes,
    store::{Db, Row, Tx},
    words,
};
use api::{
    MochiId, ThreadId, Time, mochi_settings as setting,
    mochis::{
        Approve, Changed, Config, Configure, Create, Draft, Ensure, Entrust, Get, GetBrain, GetConfig, GetPicture,
        Grant, NewSession, Open, Origin, Profile, PutOnDesk, PutPicture, Reset, Save, SaveBrain, Selection, Session,
        SetAvatar, SetGrants, SetLimits, SetRoot, Standing, Tell, Who,
    },
    notebooks::{self as notebook, Note},
    residents,
    routines::{self as routine, Routine},
    team,
    threads::Thread,
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize)]
pub struct Mochi {
    pub profile: Profile,
    pub session: Session,
    /// None until somebody changes one: it follows the profile until then.
    config: Option<Config>,
    /// The folder of its memory. A row that came from another Boite names the one it had there.
    pub brain: PathBuf,
}

impl Row for Mochi {
    const TABLE: &'static str = "mochis";
    const NAME: &'static str = "mochi";
    type Id = MochiId;

    fn id(&self) -> MochiId {
        self.profile.id
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.mochis_changed();
    }
}

impl Mochi {
    pub fn name(&self) -> &str {
        &self.profile.own.name
    }

    /// Its settings, once somebody changed one.
    fn own_config(&self) -> Option<Config> {
        self.config.clone()
    }

    pub fn thread(&self) -> ThreadId {
        self.session.thread_id
    }

    pub fn config(&self) -> Config {
        let route = self.profile.own.selection.clone();
        match &self.config {
            Some(config) => Config { default_route: route, ..config.clone() },
            None => Config {
                allowed_routes: vec![route_named("default", "Default", &route)],
                default_route: route,
                subagents: team::Config::default(),
                auto_memory: Some(true),
                nightly_tidy: Some(true),
                add_projects: Some(false),
                daily_budget_usd: None,
            },
        }
    }
}

fn route_named(id: &str, name: &str, route: &Selection) -> team::Profile {
    team::Profile {
        id: id.into(),
        name: name.into(),
        provider_id: route.provider_id.clone(),
        account_id: route.account_id,
        model: route.model.clone().unwrap_or_default(),
        effort: route.effort.clone(),
    }
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(view::snapshot);
    routes.call::<Save, _>(builtin::save);
    routes.call::<Ensure, _>(ensure);
    routes.call::<Reset, _>(builtin::reset);
    routes.call::<Create, _>(cards::create);
    routes.write::<Approve>(cards::approve);
    routes.write::<Open>(|tx, asked| profile::open(tx, asked.agent_id));
    routes.call::<PutPicture, _>(pictures::put);
    routes.call::<GetPicture, _>(pictures::get);
    routes.write::<SetAvatar>(pictures::wear);
    routes.read::<GetConfig>(|view, asked| Ok(view.get::<Mochi>(asked.agent_id)?.config()));
    routes.write::<Configure>(profile::configure);
    routes.write::<SetLimits>(set_limits);
    routes.write::<SetGrants>(profile::set_grants);
    routes.write::<NewSession>(session::ask);
    routes.read::<GetBrain>(|view, who| folder::read(&called(view, who)?.brain));
    routes.write::<SaveBrain>(folder::save);
    routes.write::<SetRoot>(folder::move_all);
    routes.write::<Note>(folder::note);
    routes.call::<PutOnDesk, _>(desk::watch);
    routes.write::<Entrust>(given::entrust);
    routes.call::<Tell, _>(facts::from_outside);
    remote::routes(routes);
    merge::routes(routes);
    routes.read::<api::domains::List>(domains::list);
    routes.write::<api::domains::Save>(domains::save);
    triggers::routes(routes);
    mail::routes(routes);
    routes.write::<routine::Save>(routines::save);
    routes.write::<routine::Remove>(routines::remove);
    routes.write::<routine::Run>(routines::run);
    routes.read::<routine::Checkpoints>(runs::list);
    routes.read::<notebook::List>(notebooks::list);
    routes.read::<notebook::Read>(notebooks::read);
    routes.write::<notebook::Write>(notebooks::write);
    routes.read::<notebook::Recall>(notebooks::recall);
    routes.read::<notebook::ListItems>(open::list);
    routes.write::<notebook::AddItem>(open::add);
    routes.write::<notebook::UpdateItem>(open::update);
    routes.write::<notebook::CloseItem>(open::close);
    routes.read::<notebook::ListTidies>(tidy::list);
    routes.write::<notebook::Tidy>(tidy::run);
    routes.write::<notebook::UndoTidy>(tidy::undo);
    routes.call::<setting::Read, _>(settings::read);
    routes.call::<setting::Request, _>(settings::request);
    routes.call::<setting::Apply, _>(settings::apply);
    routes.read::<residents::View>(resident::view);
    routes.call::<residents::List, _>(resident::list);
    routes.call::<residents::Read, _>(resident::read);
    routes.call::<residents::Act, _>(resident::act);
    routes.call::<residents::Answer, _>(resident::answer);
    routes.call::<residents::Send, _>(afar::send);
}

/// A turn is over. Whether its person is to hear of it, which is always so for one that no mochi made.
pub fn ended(tx: &mut Tx, turn: &mut Turn) -> Result<bool> {
    let Some(mochi) = of_thread(tx, turn.thread_id)? else { return Ok(true) };
    let is_news = wakes::ended(tx, &mochi, turn)?;
    *turn = tx.get(turn.id)?;
    if is_news && memory::is_read(turn) {
        memory::after(tx, &mochi, turn.id)?;
    }
    Ok(is_news)
}

/// A person stops what goes on in a conversation, and with it the passes of the mochi that lives there.
pub fn stopped(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    of_thread(tx, thread)?.map_or(Ok(()), |mochi| pass::halt(tx, Some(mochi.profile.id)))
}

/// The conversation of a turn that is over has begun its next one, if it had any.
pub fn rested(tx: &mut Tx, turn: &Turn) -> Result<()> {
    match of_thread(tx, turn.thread_id)? {
        Some(mochi) => {
            state::count(tx, turn)?;
            tidy::rested(tx, &mochi)?;
            wakes::rested(tx, &mochi)
        }
        None => desk::ended(tx, turn),
    }
}

/// A conversation changed. It is shown with the mochi whose it is, or whose desk it is on.
pub fn thread_changed(thread: &Thread, tx: &mut Tx) {
    if thread.agent_session_id.is_some()
        && !thread.unread
        && let Err(error) = state::read(tx, thread.id)
    {
        log!("{}: what was read is not counted: {error:?}", thread.id);
    }
    let on_desk = "SELECT 1 FROM desk WHERE thread = ?1 LIMIT 1";
    if thread.agent_session_id.is_some() || tx.one::<i64>(on_desk, [thread.id]).is_ok_and(|row| row.is_some()) {
        tx.mochis_changed();
    }
}

/// The agent of a conversation started another one, or wrote to it. That of a mochi hears of what becomes of it.
pub fn reached(tx: &mut Tx, from: ThreadId, to: &Thread, how: Origin) -> Result<()> {
    match of_thread(tx, from)? {
        Some(mochi) if to.agent_session_id.is_none() && to.parent_thread_id.is_none() => {
            desk::follow(tx, mochi.profile.id, to.id, how)
        }
        _ => Ok(()),
    }
}

/// Whether one conversation is that of a mochi, which leads the other, whatever that one allows to agents.
pub fn leads(db: &Db, from: ThreadId, to: &Thread) -> Result<bool> {
    of_thread(db, from)?.map_or(Ok(false), |mochi| resident::leads(db, &mochi, to))
}

/// The core starts, and no conversation goes on yet.
pub fn start(app: &'static App) -> Result<()> {
    merge::start(app)?;
    routines::start(app)?;
    builtin::start(app)?;
    providers::once_known(app);
    Ok(())
}

/// The conversation of an archived mochi comes back with it.
pub fn bring_back(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let is_away = |mochi: &Mochi| mochi.profile.own.status == Standing::Archived && mochi.profile.builtin.is_none();
    let Some(mochi) = of_thread(tx, thread)?.filter(is_away) else { return Ok(()) };
    profile::refuse_taken(tx, mochi.name(), &[mochi.profile.id])?;
    let own = Draft { status: Standing::Active, ..mochi.profile.own.clone() };
    let config = mochi.own_config();
    profile::rewrite(tx, mochi, own, config).map(drop)
}

/// The mochi that lives in a conversation.
pub fn of_thread(db: &Db, thread: ThreadId) -> Result<Option<Mochi>> {
    Ok(db.rows("WHERE thread = ?1", [thread])?.pop())
}

/// Whether the agent of a conversation works for a mochi, in the conversation of that one or on a pass beside it. It
/// works from the brain of the mochi: nothing that the person set up for their own conversations reaches it.
pub fn works_in(db: &Db, thread: &Thread) -> Result<bool> {
    Ok(thread.agent_session_id.is_some() || pass::runs(db, thread.id)?)
}

pub fn all(db: &Db) -> Result<Vec<Mochi>> {
    db.rows("ORDER BY rowid", [])
}

/// How much the open list of a folder has.
pub fn open_items(folder: &Path) -> Result<usize> {
    match std::fs::read(folder.join(open::FILE)) {
        Ok(list) => Ok(open::items(&String::from_utf8_lossy(&list)).len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

/// The one a call is about. An agent speaks for the mochi of its own conversation, and for no other.
fn called(db: &Db, who: Who) -> Result<Mochi> {
    let Some(thread) = who.thread_id else {
        return match who.agent_id {
            Some(id) => db.get(id),
            None => {
                let data = json!({ "field": "agentId", "expected": "agentId or threadId" });
                Err(Error::Wrong("agentId or threadId: expected one of them".into(), data))
            }
        };
    };
    if let Some(mochi) = of_thread(db, pass::reader(db, thread)?)? {
        if who.agent_id.is_some_and(|id| id != mochi.profile.id) {
            refuse!({ "field": "agentId" }, "agentId: a mochi acts for itself only");
        }
        return Ok(mochi);
    }
    if let Some(above) = db.get::<Thread>(thread)?.parent_thread_id
        && of_thread(db, above)?.is_some()
    {
        refuse!("This conversation works for a mochi and speaks only through its answer: put it in your report.");
    }
    refuse!("this conversation, {thread}, is not a mochi's: only a mochi does this, or the user in Boite")
}

/// By its id, or by a name that only one has.
fn by_name(db: &Db, name: &str) -> Result<Mochi> {
    if let Ok(id) = name.parse::<MochiId>() {
        return db.get(id);
    }
    let named = |mochi: &Mochi| mochi.name().to_lowercase() == name.trim().to_lowercase();
    let mut found = all(db)?.into_iter().filter(|mochi| mochi.profile.own.status != Standing::Archived).filter(named);
    match (found.next(), found.next()) {
        (Some(mochi), None) => Ok(mochi),
        (None, _) => Err(Error::missing(Mochi::NAME, name)),
        (Some(_), Some(_)) => refuse!("Several mochis are named {name}. Give the id of one."),
    }
}

/// One that comes from the Boite before this one.
pub struct Former {
    pub profile: Profile,
    pub session: Session,
    pub config: Option<Config>,
    pub routines: Vec<Routine>,
    pub brain: PathBuf,
    /// Who may use which account there.
    pub grants: Vec<Grant>,
    pub remotes: Vec<remote::Former>,
    pub triggers: Vec<triggers::Former>,
    pub mailboxes: Vec<mail::Former>,
    /// What it was yet to be told.
    pub facts: Vec<Fact>,
    pub habits: former::Habits,
}

/// Unless it `goes_on` here, its routines and what wakes it wait for a person to turn them on: that Boite may still run
/// them.
pub fn take_over(tx: &mut Tx, former: Former, goes_on: bool) -> Result<()> {
    let Former { profile, session, config, routines, brain, grants, remotes, triggers, mailboxes, facts, habits } =
        former;
    let id = profile.id;
    if tx.find::<Mochi>(profile.id)?.is_some() {
        return Ok(());
    }
    let household = household(tx)?;
    if household.grants.is_empty() {
        put_household(tx, &Household { grants, ..household })?;
    }
    let mochi = Mochi { profile: builtin::beside(tx, profile)?, session, config, brain };
    tx.put(&mochi)?;
    tidy::arm(tx)?;
    habits.take_over(tx, &mochi)?;
    remotes.into_iter().try_for_each(|former| remote::take_over(tx, former, goes_on))?;
    triggers.into_iter().try_for_each(|former| triggers::take_over(tx, former, goes_on))?;
    mailboxes.into_iter().try_for_each(|former| mail::take_over(tx, former, goes_on))?;
    for routine in routines {
        let next_at = routine.next_at.filter(|_| goes_on);
        let routine = Routine { enabled: routine.enabled && goes_on, next_at, ..routine };
        tx.put(&routine)?;
        next_at.map_or(Ok(()), |_| routines::arm(tx, &routine))?;
    }
    if goes_on { facts.into_iter().try_for_each(|fact| tell(tx, id, fact)) } else { Ok(()) }
}

/// What a change tells the clients, once however many mochis it touched.
pub fn changed(now: Time) -> Changed {
    Changed { revision: now.0 as u64 }
}
