//! Mochis: agents with a name, a memory and habits, each in one conversation that never ends.
//!
//! A mochi is a row: its [profile](profile), its session, its settings. Its memory is a [folder](folder) of plain files
//! that its person may edit: they are read when they are needed and never copied here. Its conversation is one like any
//! other, whose agent is [told](told) who it is.
//!
//! All that wakes it is a [fact](wakes): a line of text that begins a turn, or that waits for the next one. A
//! [routine](routines) is a timer that tells it one, and a conversation of its [desk](desk) that ends tells it
//! another. Where a turn of its own is over, [`ended`](wakes::ended) says what comes of it.

mod cards;
mod checks;
mod desk;
mod folder;
mod notebooks;
mod notes;
mod open;
mod pictures;
mod profile;
mod routines;
mod schedule;
mod session;
mod told;
mod view;
mod wakes;

pub use cards::declined;
pub use desk::{answered, asked, pull_moved, wants_permission};
pub use profile::check_pick;
pub use routines::due;
pub use told::{before_prompt, compacted};
pub use wakes::consider;

use crate::{
    error::{Error, Result, refuse},
    router::Routes,
    store::{Db, Row, Tx},
};
use api::{
    MochiId, ThreadId, Time,
    mochis::{
        Approve, Changed, Config, Configure, Create, Entrust, Get, GetBrain, GetConfig, GetPicture, Grant, Limits,
        NewSession, Open, Origin, Profile, PutOnDesk, PutPicture, Root, Save, SaveBrain, Selection, Session, SetAvatar,
        SetGrants, SetLimits, SetRoot, Standing, Tell, Who,
    },
    notebooks::{self as notebook, Note},
    routines::{self as routine, Routine},
    team,
    threads::Thread,
    turns::Turn,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
                event_wakes: Some(false),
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
    routes.write::<Save>(profile::save);
    routes.call::<Create, _>(cards::create);
    routes.write::<Approve>(cards::approve);
    routes.write::<Open>(|tx, asked| profile::open(tx, asked.agent_id));
    routes.call::<PutPicture, _>(pictures::put);
    routes.call::<GetPicture, _>(pictures::get);
    routes.write::<SetAvatar>(pictures::wear);
    routes.read::<GetConfig>(|view, asked| Ok(view.get::<Mochi>(asked.agent_id)?.config()));
    routes.write::<Configure>(profile::configure);
    routes.write::<SetLimits>(profile::set_limits);
    routes.write::<SetGrants>(profile::set_grants);
    routes.write::<NewSession>(session::ask);
    routes.read::<GetBrain>(|view, who| folder::read(&called(view, who)?.brain));
    routes.write::<SaveBrain>(folder::save);
    routes.write::<SetRoot>(folder::move_all);
    routes.write::<Note>(folder::note);
    routes.write::<PutOnDesk>(desk::watch);
    routes.write::<Entrust>(desk::entrust);
    routes.write::<Tell>(wakes::from_outside);
    routes.write::<routine::Save>(routines::save);
    routes.write::<routine::Remove>(routines::remove);
    routes.write::<routine::Run>(routines::run);
    routes.read::<notebook::List>(notebooks::list);
    routes.read::<notebook::Read>(notebooks::read);
    routes.write::<notebook::Write>(notebooks::write);
    routes.read::<notebook::Recall>(notebooks::recall);
    routes.read::<notebook::ListItems>(open::list);
    routes.write::<notebook::AddItem>(open::add);
    routes.write::<notebook::UpdateItem>(open::update);
    routes.write::<notebook::CloseItem>(open::close);
}

/// A turn is over. Whether its person is to hear of it, which is always so for one that no mochi made.
pub fn ended(tx: &mut Tx, turn: &mut Turn) -> Result<bool> {
    let Some(mochi) = of_thread(tx, turn.thread_id)? else { return Ok(true) };
    let is_news = wakes::ended(tx, &mochi, turn)?;
    *turn = tx.get(turn.id)?;
    Ok(is_news)
}

/// The conversation of a turn that is over has begun its next one, if it had any.
pub fn rested(tx: &mut Tx, turn: &Turn) -> Result<()> {
    match of_thread(tx, turn.thread_id)? {
        Some(mochi) => wakes::rested(tx, &mochi),
        None => desk::ended(tx, turn),
    }
}

/// A conversation changed. It is shown with the mochi whose it is, or whose desk it is on.
pub fn thread_changed(thread: &Thread, tx: &mut Tx) {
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

/// Whether the mochi of one conversation, if it has any, leads the other, whatever that one allows to agents.
pub fn leads(db: &Db, from: ThreadId, to: &Thread) -> Result<bool> {
    of_thread(db, from)?.map_or(Ok(false), |mochi| desk::leads(db, &mochi, to))
}

/// The mochi that lives in a conversation.
pub fn of_thread(db: &Db, thread: ThreadId) -> Result<Option<Mochi>> {
    Ok(db.rows("WHERE thread = ?1", [thread])?.pop())
}

pub fn all(db: &Db) -> Result<Vec<Mochi>> {
    db.rows("ORDER BY rowid", [])
}

/// The one a call is about. An agent speaks for the mochi of its own conversation, and for no other.
fn called(db: &Db, who: Who) -> Result<Mochi> {
    let Some(thread) = who.thread_id else {
        return match who.agent_id {
            Some(id) => db.get(id),
            None => Err(Error::Invalid("agentId or threadId: expected one of them".into())),
        };
    };
    if let Some(mochi) = of_thread(db, thread)? {
        return Ok(mochi);
    }
    if let Some(above) = db.get::<Thread>(thread)?.parent_thread_id
        && of_thread(db, above)?.is_some()
    {
        refuse!("This conversation works for a mochi and speaks only through its answer: put it in your report.");
    }
    refuse!("{thread} is no mochi's thread")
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

/// What is the same for all of them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Household {
    limits: Limits,
    grants: Vec<Grant>,
    /// The folder a person chose for their folders.
    root: Option<PathBuf>,
}

fn household(db: &Db) -> Result<Household> {
    db.document("mochis")
}

fn put_household(tx: &mut Tx, household: &Household) -> Result<()> {
    tx.mochis_changed();
    tx.put_document("mochis", household)
}

fn root(db: &Db, app: &crate::App) -> Result<Root> {
    let chosen = household(db)?.root;
    let custom = chosen.is_some();
    let path = chosen.unwrap_or_else(|| app.dir.join("agent-workspaces"));
    Ok(Root { path: path.to_string_lossy().into_owned(), custom })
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
}

/// Its routines wait for a person to turn them on: that Boite may still run them.
pub fn take_over(tx: &mut Tx, former: Former) -> Result<()> {
    let Former { profile, session, config, routines, brain, grants } = former;
    if tx.find::<Mochi>(profile.id)?.is_some() {
        return Ok(());
    }
    let household = household(tx)?;
    if household.grants.is_empty() {
        put_household(tx, &Household { grants, ..household })?;
    }
    tx.put(&Mochi { profile, session, config, brain })?;
    routines.into_iter().try_for_each(|routine| tx.put(&Routine { enabled: false, next_at: None, ..routine }))
}

/// What a change tells the clients, once however many mochis it touched.
pub fn changed(now: Time) -> Changed {
    Changed { revision: now.0 as u64 }
}
