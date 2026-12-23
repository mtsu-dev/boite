//! A contact is linked to one machine of the group, and the owner may open it the projects of the others. This one
//! answers for them: it asks the machine that has the project, and hands on what that one says as its own. What the
//! agents there ask of the contact [goes back](super::through) the same way.
//!
//! The contact calls a conversation of another machine by the id it has there, `~` and the start of the id of that
//! machine, and is told nothing else of it. A machine that is silent is counted, and never taken for one that has
//! nothing.

use super::{
    Known,
    copies::{Copied, Joined, Of, Opened},
    find,
    operations::{Deliver, Directory, Project, Read, Search, Stands},
    own_face, relations,
    remote::{self, Asked, Listed},
    shown, tier,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{self, Member, ask, ask::Operation, readers::admission},
    store::Db,
    talk::{
        directory::LISTED,
        mail::{Receipt, Sent},
        read::Query,
    },
};
use api::{
    Time,
    contacts::{Grant, Link},
    letters::{Address, End, Letter},
    shared::{self, Place},
    talk::{Contact, Match, Transcript},
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};
use std::time::Duration;
use tokio::time::timeout;

/// All that goes through another machine.
pub const RELAYED: [&str; 6] = [Directory::NAME, Search::NAME, Read::NAME, Deliver::NAME, Stands::NAME, Project::NAME];
/// How long a machine has to answer: the contact waits for this one meanwhile.
pub const LIMIT: Duration = Duration::from_millis(3500);
pub const MARK: char = '~';
/// How much of the id of a machine is told.
const START: usize = 16;
const SILENT: &str = "a machine holding this contact's projects did not answer";

/// A machine asks another for what a contact wants of it.
#[derive(Serialize, Deserialize)]
pub struct In {
    /// As it stands now. What was mirrored may be older.
    pub contact: Copied,
    pub operation: String,
    pub payload: Box<RawValue>,
}

/// A conversation of another machine of the group.
pub struct There {
    member: Member,
    thread: End,
}

/// How a contact calls a conversation of another machine.
pub fn alias(member: &str, thread: &End) -> Result<End> {
    thread.through(member).map_err(Error::Invalid)
}

/// The machine that a contact names in the id of a conversation, if it is one of `machines`.
fn named(machines: Vec<Member>, id: &End) -> Option<There> {
    let (thread, start) = id.as_str().rsplit_once(MARK).filter(|(_, start)| start.len() == START)?;
    let member = machines.into_iter().find(|member| member.card.core_id.starts_with(start))?;
    Some(There { member, thread: thread.parse().ok()? })
}

/// The machine of the group where a conversation is that this one calls so, and the id it has there.
pub fn owner(db: &Db, app: &App, id: &End) -> Result<Option<(String, End)>> {
    if !id.as_str().contains(MARK) {
        return Ok(Some((app.keys.id.clone(), id.clone())));
    }
    Ok(named(group::others(db, app)?, id).map(|there| (there.member.card.core_id, there.thread)))
}

/// The machines that have a project which is open to a contact.
fn holders(db: &Db, app: &App, known: &Known) -> Result<Vec<Member>> {
    let mut machines = group::others(db, app)?;
    let is_holder =
        |member: &Member| known.grants.iter().any(|grant| grant.machine.as_ref() == Some(&member.card.core_id));
    machines.retain(is_holder);
    Ok(machines)
}

/// Where a conversation is that is open to a contact on another machine.
fn located(app: &'static App, known: &Known, id: &End) -> Result<Option<There>> {
    app.read(|view| Ok(named(holders(view, app, known)?, id)))
}

/// The conversations of a machine that are in touch with some of a contact, by the ids they have there.
pub fn joined(db: &Db, contact: &str, member: &str) -> Result<Vec<Joined>> {
    let there = |one: api::contacts::Relation| {
        let (thread, start) = one.local.thread_id.as_str().rsplit_once(MARK)?;
        let is_there = one.core_id == contact && start.len() == START && member.starts_with(start);
        if !is_there {
            return None;
        }
        Some(Joined { thread_id: thread.parse().ok()?, id: one.id, remote: one.remote.thread_id })
    };
    Ok(relations::all(db)?.into_iter().filter_map(there).collect())
}

/// A contact as another machine is to know it.
pub fn copy(db: &Db, app: &App, known: &Known, member: &str) -> Result<Copied> {
    let is_there = |grant: &&Grant| grant.machine.as_deref() == Some(member);
    let opened = |grant: &Grant| Opened { project_id: grant.project_id.clone(), read_threads: grant.read_threads };
    Ok(Copied {
        core_id: known.core_id.clone(),
        name: known.name.clone(),
        min_tier: tier::least(db, None)?,
        link: shown(app, db, known)?.link,
        offers: known.offers.iter().map(|offer| offer.name.clone()).collect(),
        capabilities: known.capabilities.clone(),
        project_offers: known.offers.clone(),
        grants: known.grants.iter().filter(is_there).map(opened).collect(),
        relations: joined(db, &known.core_id, member)?,
    })
}

/// All that a machine is asked for a contact on: it is the same when the answer is there, or the answer is for nobody.
#[derive(PartialEq)]
struct Ground {
    admission: String,
    added_at: Time,
    grants: Vec<Grant>,
    copied: Copied,
}

fn ground(app: &'static App, contact: &str, member: &str) -> Result<(Ground, Link)> {
    app.read(|view| {
        let Some(known) = find(view, contact)? else { refuse!("no longer a contact") };
        let mut copied = copy(view, app, &known, member)?;
        let link = std::mem::take(&mut copied.link);
        let grants = known.grants.iter().filter(|grant| grant.machine.as_deref() == Some(member)).cloned().collect();
        Ok((Ground { admission: admission(view, app, member)?, added_at: known.added_at, grants, copied }, link))
    })
}

/// Asks a machine for a contact. The answer is for nobody if anything of that changed meanwhile.
async fn ask_there<O: Operation>(
    app: &'static App,
    contact: &str,
    member: &Member,
    body: &O::Body,
) -> Result<O::Answer> {
    let id = &member.card.core_id;
    let (before, link) = ground(app, contact, id)?;
    let said = hand_in::<O>(app, member, Copied { link, ..before.copied.clone() }, body).await;
    if ground(app, contact, id)?.0 != before {
        refuse!("relay: contact, member admission or project permissions changed during request");
    }
    said
}

/// What a machine refuses is refused to the contact, in its words. The contact does not hear who was silent.
async fn hand_in<O: Operation>(
    app: &'static App,
    member: &Member,
    contact: Copied,
    body: &O::Body,
) -> Result<O::Answer> {
    let name = &member.card.name;
    let asked = In { contact, operation: O::NAME.into(), payload: to_raw_value(body)? };
    let said = timeout(LIMIT, ask::ask::<ask::In>(app, member, &asked)).await;
    let silent = |why: String| {
        log!(Info, "contacts: {name} did not answer for a contact: {why}");
        Error::Unavailable(SILENT.into())
    };
    let said = match said {
        Ok(Ok(said)) => said,
        Ok(Err(Error::Refused(why))) => return Err(Error::Refused(why)),
        Ok(Err(error)) => return Err(silent(error.problem().message)),
        Err(_) => return Err(silent("it took too long".into())),
    };
    serde_json::from_str(said.get()).map_err(|error| silent(error.to_string()))
}

/// Who answers, as a contact reads it.
fn own(app: &'static App) -> Result<String> {
    app.read(|view| own_face(view))
}

/// A conversation of another machine, as one of this one.
fn outward(app: &App, own: &str, member: &Member, there: Contact) -> Result<Contact> {
    let id = &member.card.core_id;
    let there = remote::theirs(id, own, there)?;
    Ok(Contact { core_id: app.keys.id.clone(), thread_id: alias(id, &there.thread_id)?, ..there })
}

/// What each machine has for a contact, and how many did not say.
async fn gather<O, T>(
    app: &'static App,
    known: &Known,
    asked: &Asked,
    outward: impl Fn(&Member, T) -> Result<T>,
) -> Result<(Vec<T>, u16)>
where
    O: Operation<Body = Asked, Answer = Listed<T>>,
{
    let holders = app.read(|view| holders(view, app, known))?;
    let all = join_all(holders.iter().map(|member| ask_there::<O>(app, &known.core_id, member, asked))).await;
    let (mut found, mut silent) = (vec![], 0);
    for (member, said) in holders.iter().zip(all) {
        let entries = said.map(|said| said.parts().0).and_then(|entries| {
            let is_list = entries.len() <= LISTED;
            let shown = entries.into_iter().map(|one| outward(member, one)).collect::<Result<Vec<_>>>()?;
            if is_list { Ok(shown) } else { Err(Error::Invalid("expected up to 100 threads".into())) }
        });
        match entries {
            Ok(entries) => found.extend(entries),
            Err(_) => silent += 1,
        }
    }
    Ok((found, silent))
}

pub async fn directory(app: &'static App, known: &Known) -> Result<(Vec<Contact>, u16)> {
    let own = own(app)?;
    gather::<Directory, _>(app, known, &Asked::default(), |member, one| outward(app, &own, member, one)).await
}

pub async fn search(app: &'static App, known: &Known, words: &[String]) -> Result<(Vec<Match>, u16)> {
    let (own, asked) = (own(app)?, Asked::of(words));
    let shown = |member: &Member, one: Match| {
        remote::check_match(&one)?;
        Ok(Match { contact: outward(app, &own, member, one.contact)?, ..one })
    };
    gather::<Search, _>(app, known, &asked, shown).await
}

/// What was said in a conversation of another machine, if it is one.
pub async fn read(app: &'static App, known: &Known, asked: &Query) -> Result<Option<Transcript>> {
    let Some(There { member, thread }) = located(app, known, &asked.thread_id)? else { return Ok(None) };
    let query = Query { thread_id: thread.clone(), page: asked.page.clone() };
    let found = ask_there::<Read>(app, &known.core_id, &member, &query).await?;
    if found.contact.thread_id != thread {
        return Err(Error::Unavailable(SILENT.into()));
    }
    Ok(Some(Transcript { contact: outward(app, &own(app)?, &member, found.contact)?, ..found }))
}

/// Hands on a letter for a conversation of another machine, if it is for one.
pub async fn deliver(app: &'static App, known: &Known, letter: &Letter) -> Result<Option<Receipt>> {
    if letter.to.core_id != app.keys.id {
        return Ok(None);
    }
    let there = match located(app, known, &letter.to.thread_id)? {
        Some(there) => Some(there),
        // Two that are in touch write to each other, whatever is open.
        None => app.read(|view| {
            let touch = relations::between(view, &known.core_id, &letter.to.thread_id, &letter.from.thread_id)?;
            Ok(if touch.is_some() { named(group::others(view, app)?, &letter.to.thread_id) } else { None })
        })?,
    };
    let Some(There { member, thread }) = there else { return Ok(None) };
    let to = Address { core_id: member.card.core_id.clone(), thread_id: thread };
    let sent = Letter { to, ..letter.clone() };
    let mut receipt = ask_there::<Deliver>(app, &known.core_id, &member, &sent).await?;
    if receipt.id != letter.id {
        return Err(Error::Unavailable(SILENT.into()));
    }
    receipt.to = letter.to.clone();
    Ok(Some(receipt))
}

/// How a letter stands that this machine does not know: another one may. It is unknown once all of them said so.
pub async fn stands(app: &'static App, known: &Known, asked: &Sent) -> Result<Receipt> {
    let machines = app.read(|view| {
        let mut machines = holders(view, app, known)?;
        for member in group::others(view, app)? {
            let id = &member.card.core_id;
            let is_in = machines.iter().any(|holder| holder.card.core_id == *id);
            if !is_in && !joined(view, &known.core_id, id)?.is_empty() {
                machines.push(member);
            }
        }
        Ok(machines)
    })?;
    let all = join_all(machines.iter().map(|member| ask_there::<Stands>(app, &known.core_id, member, asked))).await;
    let mut is_silent = false;
    for (member, said) in machines.iter().zip(all) {
        match said {
            Ok(mut receipt) => {
                let thread_id = alias(&member.card.core_id, &receipt.to.thread_id)?;
                receipt.to = Address { core_id: app.keys.id.clone(), thread_id };
                return Ok(receipt);
            }
            Err(Error::Refused(_)) => {}
            Err(_) => is_silent = true,
        }
    }
    if is_silent { Err(Error::Unavailable(SILENT.into())) } else { refuse!("unknown receipt") }
}

/// What a project of another machine stands on that is open to a contact. None once it is not.
#[derive(PartialEq)]
pub struct Stake {
    admission: String,
    added_at: Time,
    grant: Grant,
}

pub fn stake(db: &Db, app: &App, contact: &str, place: &Place) -> Result<Option<Stake>> {
    let is_it = |grant: &Grant| grant.machine.as_ref() == Some(&place.core_id) && grant.project_id == place.project_id;
    let Some(known) = find(db, contact)?.filter(|_| group::member(db, &place.core_id).is_ok()) else { return Ok(None) };
    let Some(grant) = known.shown.grants.into_iter().find(is_it) else { return Ok(None) };
    let admission = admission(db, app, &place.core_id)?;
    Ok(Some(Stake { admission, added_at: known.shown.added_at, grant }))
}

/// Hands on what a contact asks of a project of another machine that [belongs together](super::shared) with one of its
/// own.
pub async fn associated(app: &'static App, contact: &str, there: &Place, asked: &shared::Asked) -> Result<Value> {
    let found = app.read(|view| {
        let Some(before) = stake(view, app, contact, there)? else { return Ok(None) };
        let known = super::get(view, contact)?;
        let copied = copy(view, app, &known, &there.core_id)?;
        Ok(Some((before, group::member(view, &there.core_id)?, copied)))
    })?;
    let Some((before, member, copied)) = found else {
        refuse!("route.target: member project is not granted to this contact");
    };
    let said = hand_in::<Project>(app, &member, copied, asked).await;
    if app.read(|view| stake(view, app, contact, there))? != Some(before) {
        refuse!("route.target: member or project grant changed during request");
    }
    said
}

/// Asks a machine whether a project of its can be opened to somebody, and what it is called.
pub async fn project(app: &'static App, member: &Member, project_id: &str) -> Result<String> {
    let name = &member.card.name;
    let asked = Of { project_id: project_id.into() };
    let away = |why: String| {
        Err(Error::Unavailable(format!("{name} did not answer ({why}); open its project while it is on")))
    };
    match timeout(LIMIT, ask::ask::<ask::Project>(app, member, &asked)).await {
        Ok(Ok(project)) if !project.name.trim().is_empty() => Ok(crate::words::start(&project.name, 200)),
        Ok(Ok(_)) => away("it says no name".into()),
        Ok(Err(Error::Refused(why))) => Err(Error::Invalid(format!("projectId: {name} says {why}"))),
        Ok(Err(error)) => away(error.problem().message),
        Err(_) => away("it took too long".into()),
    }
}
