//! How the two sides hear of a [request](super::requests): what was asked, what became of it, that it was taken back,
//! or that what it put in touch ended. Each waits until the contact heard it, and the conversation that asked has a
//! letter of its core then.

use super::{
    Known, dashed, face, find, get, mail,
    operations::{Answer as Answers, Ask as Asks, Cancel, Relation as Ends},
    relations, remote, repository,
    requests::{self, Kept, MOST, all, edit, keep},
    sync::Heard,
    tier,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group, letters, projects,
    store::{Db, Tx},
    talk, words,
};
use api::{
    Time,
    contacts::{Decider, Direction, Near, Outcome, Outside, Project, Request, Target, Want},
    is_false,
    letters::{Correspondent, End, Letter, Mode, Origin},
    none,
    talk::{Contact, LONGEST},
    threads::{Thread, ThreadStatus},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long the answer waits for the conversation that asked.
const FRESH: Duration = Duration::from_secs(6 * 60 * 60);
/// How many conversations of an opened project the answer names.
const NAMED: usize = 20;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    id: String,
    from: Correspondent,
    text: String,
    #[serde(default, skip_serializing_if = "none")]
    git_remote: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    want: Option<Want>,
    #[serde(default, skip_serializing_if = "none")]
    target: Option<Target>,
}

/// A request, by the name it has at the side that sent it.
#[derive(Serialize, Deserialize)]
pub struct Named {
    id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    id: String,
    status: Outcome,
    #[serde(default, skip_serializing_if = "none")]
    decided_by: Option<Decider>,
    #[serde(default, skip_serializing_if = "none")]
    decided_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    project: Option<Project>,
    #[serde(default, skip_serializing_if = "none")]
    reason: Option<String>,
    /// Those of the project that was opened.
    #[serde(default)]
    threads: Vec<Contact>,
    #[serde(default, skip_serializing_if = "none")]
    relation: Option<Touch>,
    /// The two were in touch before: taking this request back ends nothing.
    #[serde(default, skip_serializing_if = "is_false")]
    reused_relation: bool,
}

#[derive(Serialize, Deserialize)]
struct Touch {
    id: String,
    thread: Correspondent,
}

#[derive(Serialize, Deserialize)]
pub struct Over {
    ok: bool,
    cancelled: bool,
}

/// A name that either side may give to something.
fn is_name(id: &str) -> bool {
    (1..=100).contains(&id.len()) && id.bytes().all(|it| it.is_ascii_alphanumeric() || b"-_".contains(&it))
}

fn check_name(field: &str, id: &str) -> Result<()> {
    if is_name(id) {
        return Ok(());
    }
    Err(Error::Invalid(format!("{field}: expected 1 to 100 letters, digits, - or _")))
}

/// Tells a contact all that waits for it, in the order it needs. Gives whether it heard all of it.
pub async fn tell(app: &'static App, known: &Known) -> Result<bool> {
    let id = &known.core_id;
    let queued = |view: &Db| Ok::<_, Error>(all(view)?.into_iter().filter(|one| one.shown.core_id == *id));
    for one in app.read(|view| Ok(queued(view)?.filter(|one| one.pending_send).collect::<Vec<_>>()))? {
        // It may have been taken back while those before it went.
        let request =
            app.read(|view| Ok(queued(view)?.find(|now| now.pending_send && now.shown.id == one.shown.id)))?;
        let Some(request) = request else { continue };
        let said = match request.shown.direction {
            Direction::Out => super::ask::ask::<Asks>(app, known, &asks(&request)).await.map(drop),
            Direction::In => {
                let answer = app.read(|view| answer(view, app, known, &request))?;
                super::ask::ask::<Answers>(app, known, &answer).await.map(drop)
            }
        };
        let Some(refusal) = heard(said) else { return Ok(false) };
        app.write(|tx| went(tx, &request, refusal))?;
    }
    for one in app.read(|view| Ok(queued(view)?.filter(|one| one.pending_cancel).collect::<Vec<_>>()))? {
        let name = Named { id: one.shown.id };
        if heard(super::ask::ask::<Cancel>(app, known, &name).await).is_none() {
            return Ok(false);
        }
        app.write(|tx| edit(tx, &name.id, |request| request.pending_cancel = false))?;
    }
    for relation in app.read(|view| relations::untold(view, id))? {
        let ended = relations::Told { id: relation, ended: true };
        // The answer that began it goes first, or it would begin after its end.
        let begins = |one: &Kept| one.pending_send && one.shown.relation.as_ref().is_some_and(|it| it.id == ended.id);
        if app.read(|view| Ok(queued(view)?.any(|one| begins(&one))))? {
            continue;
        }
        if heard(super::ask::ask::<Ends>(app, known, &ended).await).is_none() {
            return Ok(false);
        }
        app.write(|tx| relations::told(tx, id, &ended.id))?;
    }
    Ok(true)
}

/// Whether the contact heard, and what it said against it. An older one that knows nothing of it says so for ever.
fn heard<T>(said: Result<T>) -> Option<Option<String>> {
    match said {
        Ok(_) => Some(None),
        Err(Error::Refused(why)) => Some(Some(why)),
        Err(_) => None,
    }
}

fn asks(Kept { shown, .. }: &Kept) -> Ask {
    Ask {
        id: shown.id.clone(),
        from: shown.from.clone(),
        text: shown.text.clone(),
        git_remote: shown.git_remote.clone(),
        want: shown.want,
        target: shown.target.clone().map(|target| Target { title: None, ..target }),
    }
}

fn answer(db: &Db, app: &App, known: &Known, Kept { shown, remote_id, .. }: &Kept) -> Result<Answer> {
    let threads = match &shown.project {
        Some(project) if shown.status == Outcome::Accepted => remote::of_project(db, app, known, &project.id)?,
        _ => vec![],
    };
    let relation = shown
        .relation
        .as_ref()
        .map(|it| Ok::<_, Error>(Touch { id: it.id.clone(), thread: near(db, app, &it.local)? }));
    Ok(Answer {
        id: remote_id.clone().unwrap_or_else(|| shown.id.clone()),
        status: shown.status,
        decided_by: shown.decided_by,
        decided_at: shown.decided_at,
        project: shown.project.clone(),
        reason: shown.reason.clone(),
        threads,
        relation: relation.transpose()?,
        reused_relation: shown.relation.as_ref().is_some_and(|it| it.request_id != shown.id),
    })
}

/// The end of a relation here, as the contact reads it. One that is gone since still has its address.
fn near(db: &Db, app: &App, near: &Near) -> Result<Correspondent> {
    if let Some(id) = near.thread_id.thread()
        && let Some(thread) = db.find::<Thread>(id)?
    {
        return mail::card(db, app, &thread);
    }
    Ok(Correspondent {
        machine: face(db)?.unwrap_or_else(group::own_name),
        ..bare(app.keys.id.clone(), near.thread_id.clone(), near.title.clone())
    })
}

fn bare(core_id: String, thread_id: End, title: String) -> Correspondent {
    Correspondent {
        core_id,
        thread_id,
        title,
        machine: String::new(),
        resources: String::new(),
        status: ThreadStatus::Idle,
        mode: Mode::Brief,
        project: None,
        agent: None,
        branch: None,
        shared_thread: None,
    }
}

/// The contact has it. If it wants nothing of what was asked, the conversation that asked is told now.
fn went(tx: &mut Tx, request: &Kept, refusal: Option<String>) -> Result<()> {
    let (now, mut is_over) = (tx.now, false);
    let after = edit(tx, &request.shown.id, |current| {
        current.pending_send = false;
        let is_open = current.shown.direction == Direction::Out && current.shown.status == Outcome::Pending;
        if let Some(why) = refusal.filter(|_| is_open) {
            (current.shown.status, current.shown.reason) = (Outcome::Refused, Some(why));
            current.shown.decided_at = Some(now);
            is_over = true;
        }
    })?;
    match after.filter(|_| is_over) {
        Some(after) => tell_asker(tx, &after, &[]),
        None => Ok(()),
    }
}

/// An agent of a contact asks for something of this machine.
pub async fn asked(app: &'static App, from: Known, ask: Ask) -> Result<Named> {
    let Ask { id, from: card, text, git_remote, want, target } = ask;
    check_name("ask.id", &id)?;
    app.write(|tx| {
        let known = get(tx, &from.core_id)?;
        let card = mail::checked(&known, card)?;
        let mut requests = all(tx)?;
        let theirs = |one: &&Kept| one.shown.direction == Direction::In && one.shown.core_id == known.core_id;
        if requests.iter().filter(theirs).any(|one| one.remote_id.as_ref() == Some(&id)) {
            return Ok(Named { id });
        }
        tier::check_heard(tx, card.agent.as_deref())?;
        if requests.iter().filter(theirs).filter(|one| one.shown.status == Outcome::Pending).count() >= MOST {
            refuse!("at most {MOST} of your requests may wait here; wait for the owner to answer");
        }
        let git_remote = git_remote.map(|remote| repository::checked(&remote, "ask.gitRemote")).transpose()?;
        // Only a mochi puts two conversations in touch, and this Boite has none that does. With one, a request has
        // `Stage::Bot` here and waits for it.
        if matches!(want, Some(Want::Talk | Want::Thread)) {
            let own = face(tx)?.unwrap_or_else(group::own_name);
            refuse!("{own} has no Operator to put threads in touch; its owner opens Contacts in the app to create it");
        }
        let text = words::text("ask.text", &text, LONGEST, true)?;
        let shown = Request { want, target, git_remote, ..requests::new(tx, Direction::In, &known, card, text) };
        requests.push(Kept { pending_send: false, remote_id: Some(id.clone()), ..Kept::new(shown) });
        keep(tx, requests)?;
        Ok(Named { id })
    })
}

/// A contact takes back what it asked.
pub async fn cancelled(app: &'static App, from: Known, Named { id }: Named) -> Result<Over> {
    check_name("cancel.id", &id)?;
    app.write(|tx| {
        let is_it = |one: &Kept| {
            one.shown.direction == Direction::In
                && one.shown.core_id == from.core_id
                && one.remote_id.as_ref() == Some(&id)
                && one.shown.status == Outcome::Pending
        };
        let Some(request) = all(tx)?.into_iter().find(is_it) else { return Ok(Over { ok: true, cancelled: false }) };
        let now = tx.now;
        edit(tx, &request.shown.id, |request| {
            (request.shown.status, request.shown.decided_at) = (Outcome::Cancelled, Some(now));
            (request.shown.stage, request.shown.plan) = (None, None);
        })?;
        Ok(Over { ok: true, cancelled: true })
    })
}

/// A contact decided what an agent here asked.
pub async fn answered(app: &'static App, from: Known, answer: Answer) -> Result<Heard> {
    if answer.threads.len() > 100 {
        return Err(Error::Invalid("answer.threads: expected up to 100 agents".into()));
    }
    if let Some(relation) = &answer.relation {
        check_name("answer.relation.id", &relation.id)?;
    }
    app.write(|tx| {
        let known = get(tx, &from.core_id)?;
        let request = all(tx)?.into_iter().find(|one| one.shown.id == answer.id && one.is_out_to(&known.core_id));
        let Some(before) = request else {
            return Err(Error::Invalid("answer.id: expected a request this core sent you".into()));
        };
        let threads =
            answer.threads.iter().map(|one| remote::theirs(&known, one.clone())).collect::<Result<Vec<_>>>()?;
        let is_accepted = answer.status == Outcome::Accepted;
        if before.shown.status == Outcome::Cancelled && is_accepted && !answer.reused_relation {
            let made = answer.relation.as_ref().map(|relation| &relation.id);
            // Nobody here takes what it made.
            if let Some(id) = made.filter(|id| !is_known(tx, &known, id)) {
                relations::withdraw(tx, &known.core_id, id)?;
            }
        }
        if before.shown.status != Outcome::Pending {
            return Ok(Heard { ok: true });
        }
        let after = settled(tx, &known, &before, answer)?;
        let after = edit(tx, &before.shown.id, |request| *request = after)?.unwrap_or(before);
        tell_asker(tx, &after, &threads)?;
        Ok(Heard { ok: true })
    })
}

fn is_known(db: &Db, known: &Known, id: &str) -> bool {
    relations::all(db).is_ok_and(|all| all.iter().any(|one| one.core_id == known.core_id && one.id == *id))
}

/// A request with what the contact made of it.
fn settled(tx: &mut Tx, known: &Known, before: &Kept, answer: Answer) -> Result<Kept> {
    if !matches!(answer.status, Outcome::Accepted | Outcome::Refused) {
        return Err(Error::Invalid("answer.status: expected accepted or refused".into()));
    }
    let Some(decided_by) = answer.decided_by else {
        return Err(Error::Invalid("answer.decidedBy: expected owner, bot, match or concierge".into()));
    };
    let mut request = Kept { pending_send: false, ..before.clone() };
    let shown = &mut request.shown;
    (shown.status, shown.decided_by) = (answer.status, Some(decided_by));
    (shown.decided_at, shown.stage) = (Some(answer.decided_at.unwrap_or(tx.now)), None);
    if answer.status == Outcome::Refused {
        let why = answer.reason.unwrap_or_default();
        shown.reason = Some(words::text("answer.reason", &why, 500, true)?);
        return Ok(request);
    }
    let is_met = answer.relation.is_some();
    if let Some(Touch { id, thread }) = answer.relation {
        let (thread, id) = (mail::checked(known, thread)?, Some(id));
        let near = Near { thread_id: shown.from.thread_id.clone(), title: shown.from.title.clone() };
        match relations::add(tx, known, id, near, thread, shown.id.clone()) {
            Ok(relation) => shown.relation = Some(relation),
            // What was accepted is, all the same.
            Err(error) => log!("contacts: a relation with {} is not kept: {error:?}", known.name),
        }
    }
    let project = answer.project.or_else(|| (!is_met).then(|| Project { id: String::new(), name: String::new() }));
    if let Some(Project { id, name }) = project {
        let id = words::text("answer.project.id", &id, 128, true)?;
        shown.project = Some(Project { id, name: words::text("answer.project.name", &name, 200, true)? });
    }
    Ok(request)
}

/// The conversation that asked hears what became of it, in a letter of its own core.
pub fn tell_asker(tx: &mut Tx, request: &Kept, threads: &[Contact]) -> Result<()> {
    let shown = &request.shown;
    let Some(asker) = shown.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten() else {
        return Ok(());
    };
    if asker.archived {
        return Ok(());
    }
    let name = find(tx, &shown.core_id)?.map_or_else(|| shown.contact.clone(), |known| known.name.clone());
    let title = words::start(&format!("Answer to your request to {name}"), 200);
    let end = shown.id.parse().map_err(anyhow::Error::msg::<String>)?;
    let from = Correspondent { machine: name.clone(), ..bare(shown.core_id.clone(), end, title) };
    let said = words::start(&body(shown, &name, threads)?, LONGEST);
    let project = projects::of(tx, &asker)?.map(|project| project.name);
    let letter = letters::new(tx, letters::name(), Origin::Contact, &asker, &asker, said);
    let contact = (!request.own_end).then(|| Outside { core_id: shown.core_id.clone(), name });
    talk::post(tx, Letter { from, contact, to_project: project, expires_at: tx.now + FRESH, ..letter })
}

fn body(shown: &Request, name: &str, threads: &[Contact]) -> Result<String> {
    let who = match shown.decided_by {
        Some(Decider::Owner) => name.to_string(),
        Some(Decider::Bot) => format!("{name}'s Operator"),
        Some(Decider::Match | Decider::Concierge) => format!("{name}'s Boite automatically"),
        None => format!("{name}'s Boite"),
    };
    if shown.status != Outcome::Accepted {
        return Ok(format!("{who} refused your request: {}", shown.reason.as_deref().unwrap_or("no reason given")));
    }
    if let Some(relation) = &shown.relation {
        let at = format!("{}/{}", dashed(name), relation.remote.thread_id);
        let title = serde_json::to_string(&relation.remote.title)?;
        return Ok(format!("{who} put you in touch with {title} ({at}). Write to it with boite send {at} <text>."));
    }
    let project = serde_json::to_string(shown.project.as_ref().map_or("", |project| &project.name))?;
    let mut named = vec![];
    for one in threads.iter().take(NAMED) {
        let status = if one.status == ThreadStatus::Idle { String::new() } else { format!(", {}", word(one.status)?) };
        let title = serde_json::to_string(&one.title)?;
        named.push(format!("{title} ({}/{}{status})", dashed(&one.machine), one.thread_id));
    }
    let list = if named.is_empty() {
        "No thread of it can be reached yet.".to_string()
    } else {
        format!("Its threads: {}.", named.join("; "))
    };
    Ok(format!(
        "{who} opened its project {project} to you. {list} Write to one with boite send <contact>/<thread-id> <text>; \
         boite threads shows them."
    ))
}

fn word(status: ThreadStatus) -> Result<String> {
    Ok(serde_json::to_value(status)?.as_str().unwrap_or_default().into())
}
