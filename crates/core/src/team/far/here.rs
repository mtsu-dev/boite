//! What the machine of a parent asks of this one, where its child works, or is to.
//!
//! The child runs with the accounts, the settings and the limits that are here. What is believed of the other machine
//! is which of its conversations asks, and then only about the children that it had this one start.

use super::{
    Away, Guest, admit, admit_guest, next, state,
    wire::{Allowed, Asked, GoesOn, Of, Page, Parent, Receipt, Route, Start, Started, Stop, Stopped, Stops, Words},
};
use crate::{
    App, accounts,
    error::{Error, Result, log, refuse},
    group::{self, Member, ask as operations},
    letters,
    mochis::afar::here as steward,
    projects,
    store::{Db, Document, Tx, View},
    team::{
        asking::give,
        chosen::{self, Chosen},
        ends::LONGEST,
        is_at_work, models,
        spawn::{self, For},
        unread, view,
    },
    threads, turns,
};
use api::{
    AccountId, ThreadId, Time,
    accounts::Account,
    letters::{Correspondent, Letter, LetterStatus, Origin},
    messages::Text,
    projects::{Project, ProjectKind},
    providers::tier,
    team::{CONVERSATION, Config, Models, ResultPage},
    threads::{ArchiveParams, Thread, ThreadStatus},
};
use serde_json::json;

pub async fn start(app: &'static App, from: Member, asked: Asked) -> Result<Option<Started>> {
    let (parent, request, print) = match &asked {
        Asked::Start(start) => (start.parent.thread_id, &start.request_id, &start.fingerprint),
        Asked::Lookup(lookup) => (lookup.parent_id, &lookup.request_id, &lookup.fingerprint),
    };
    let known = |db: &Db| {
        let filter = "WHERE machine = ?1 AND data ->> 'parent' = ?2 AND data ->> 'request' = ?3";
        let known = db.rows::<Guest>(filter, (&from.card.core_id, parent, request))?.pop();
        if known.as_ref().is_some_and(|known| known.print != *print) {
            refuse!("delegation.start.requestId was already used for different content");
        }
        Ok(known.map(|known| known.id))
    };
    if let Some(child) = app.read(|view| known(view))? {
        return started(app, child).map(Some);
    }
    let Asked::Start(start) = &asked else { return Ok(None) };
    check(start)?;
    let here = group::own_name();
    let (stand_in, project) = app.read(|view| {
        admit(view, &from)?;
        let project = project(view, &from, start, &here)?;
        let mut stand_in = stand_in(view, &start.route.provider_id, projects::folder_of(&project, "")?)?;
        (stand_in.id, stand_in.project_id) = (parent, Some(project.id));
        stand_in.model = start.route.model.clone();
        // A machine that does not say so may have a parent that nobody else is to hear of.
        stand_in.incognito_parent = start.parent.incognito != Some(false);
        Ok((stand_in, project))
    })?;
    let chosen = route(app, &stand_in, &start.route, &here).await?;
    let account = chosen.account_id;
    let ready =
        spawn::ready(app, &stand_in, chosen, start.context.clone(), start.permission_mode, start.worktree).await?;
    let child = app.write(|tx| {
        // The same request may have come twice at once, and the owner may have changed their mind meanwhile.
        if let Some(child) = known(tx)? {
            return Ok(child);
        }
        admit(tx, &from)?;
        if is_for_mochi(start) {
            steward::of_child(tx, &from, parent, Some(project.id.as_str()), Some(account))?;
        }
        let child = spawn::born(tx, &stand_in, ready, start.title.clone(), start.task.clone(), For::Elsewhere)?;
        let Start { parent: Parent { thread_id, title, project_id, project: of, .. }, .. } = &**start;
        tx.put(&Guest {
            id: child.id,
            parent,
            request: request.clone(),
            print: print.clone(),
            machine: from.card.core_id.clone(),
            name: from.card.name.clone(),
            title: title.clone(),
            project_id: project_id.clone(),
            project: of.clone(),
            stop: 0,
            silent: None,
            at: next(tx.now, 0),
            told: 0,
            gone: false,
            workflow: start.workflow.unwrap_or_else(|| is_step(request)),
            ended: None,
            mochi: is_for_mochi(start),
        })?;
        let name = &from.card.name;
        let by =
            json!({ "threadId": thread_id, "title": title, "projectId": project_id, "project": of, "machine": name });
        let more = [("displayText".to_string(), json!(start.task)), ("startedBy".to_string(), by)];
        let text = spawn::brief(tx, &child, &start.task)?;
        turns::begin_with(tx, &child, Text { text, more: more.into_iter().collect(), ..Text::default() })?;
        Ok(child.id)
    })?;
    started(app, child).map(Some)
}

fn started(app: &'static App, child_id: ThreadId) -> Result<Started> {
    app.read(|view| {
        let guest = view.get::<Guest>(child_id)?;
        if guest.gone {
            refuse!("delegation.start: this subagent was deleted on {}", group::own_name());
        }
        Ok(Started { child_id, at: guest.at, state: state(view, &guest)? })
    })
}

/// The name of a request that only the run of a workflow gives, from a machine that does not say so.
fn is_step(request: &str) -> bool {
    let hash = request.strip_prefix("wf-").filter(|hash| hash.len() == 64);
    hash.is_some_and(|hash| hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
}

fn is_for_mochi(start: &Start) -> bool {
    start.mochi == Some(true)
}

/// What a machine sends is no longer than what an agent of this one may say.
fn check(start: &Start) -> Result<()> {
    let parent = &start.parent;
    for (what, text, most) in [
        ("task", &start.task, spawn::TASK),
        ("title", &start.title, spawn::TITLE),
        ("parent.title", &parent.title, 200),
        ("requestId", &start.request_id, 128),
        ("fingerprint", &start.fingerprint, 128),
    ] {
        if text.trim().is_empty() || text.chars().count() > most {
            refuse!("delegation.start.{what}: expected 1 to {most} characters");
        }
    }
    if parent.project_id.len() > 128 || parent.project.chars().count() > 200 {
        refuse!("delegation.start.parent.project: expected at most 200 characters");
    }
    Ok(())
}

/// Where a child works: in the project that was named, or in the one that has the name of its parent's.
fn project(db: &Db, from: &Member, start: &Start, here: &str) -> Result<Project> {
    if is_for_mochi(start) {
        // Never one that has the name of its own.
        return steward::of_child(db, from, start.parent.thread_id, start.project.as_deref(), None);
    }
    if let Some(named) = &start.project {
        return threads::project(db, named);
    }
    let mut all = db.rows::<Project>("ORDER BY rowid", [])?;
    all.retain(|project| project.kind != Some(ProjectKind::Drafts));
    let name = start.parent.project.trim();
    let mut found: Vec<_> = all.iter().filter(|it| it.name.trim().to_lowercase() == name.to_lowercase()).collect();
    match found.len() {
        1 => Ok(found.remove(0).clone()),
        0 => {
            let names = all.iter().map(|project| &*project.name).collect::<Vec<_>>().join(", ");
            let (name, names) = (
                if name.is_empty() { "like the parent's" } else { name },
                if names.is_empty() { "none" } else { &names },
            );
            refuse!(
                "delegation.start.project: {here} has no project named {name}; name one of its projects with \
                 --project: {names}"
            )
        }
        many => {
            refuse!("delegation.start.project: {many} projects are named {name} on {here}; name one with --project")
        }
    }
}

/// A conversation in the place of a parent that is not here, on the account that a child of it would have.
pub fn stand_in(view: &View, provider: &str, cwd: String) -> Result<Thread> {
    let all = view.rows::<Account>("ORDER BY rowid", [])?;
    let own = accounts::first_choice(all.iter().filter(|account| account.provider_id == provider));
    let Some(account) = own.or(all.first()) else {
        refuse!("{provider} is not signed in on {}; name a model of it with --model: none", group::own_name());
    };
    let account_id = own.map_or_else(AccountId::new, |own| own.id);
    Ok(Thread { provider_id: provider.into(), account_id, ..threads::blank(Time::now(), account, cwd) })
}

/// Whether this machine has the model that is asked.
pub async fn has(app: &'static App, stand_in: &Thread, asked: &Route) -> Result<bool> {
    Ok(is_known(&models::known(app, stand_in, |known| is_known(known, asked)).await?, asked))
}

fn is_known(known: &Models, Route { provider_id, model, .. }: &Route) -> bool {
    model.as_deref().is_none_or(|model| chosen::listed(known, provider_id, model).is_some())
}

/// The account and the model of this machine that are what was asked. What an agent chose from the list of this machine
/// is had as it was, or not at all; the choices of its parent are had as far as they are here.
pub async fn route(app: &'static App, stand_in: &Thread, asked: &Route, here: &str) -> Result<Chosen> {
    let Route { provider_id, model, effort, speed, strict } = asked;
    let known = models::known(app, stand_in, |known| is_known(known, asked)).await?;
    let labels = || {
        let labels = known.choices.iter().map(models::label).collect::<Vec<_>>().join(", ");
        if labels.is_empty() { "none".into() } else { labels }
    };
    let is_there = app.providers.available().iter().any(|provider| provider.id == *provider_id);
    if !is_there || app.read(|view| view.find::<Account>(stand_in.account_id))?.is_none() {
        refuse!("{provider_id} is not signed in on {here}; name a model of {here} with --model: {}", labels());
    }
    let chosen = Chosen {
        profile_id: CONVERSATION.into(),
        provider_id: provider_id.clone(),
        account_id: stand_in.account_id,
        model: model.clone(),
        effort: None,
        speed: None,
    };
    let Some(model) = model else { return Ok(chosen) };
    // An older name of it may say how hard to think.
    let Some((choice, own)) = chosen::listed(&known, provider_id, model) else {
        refuse!("{provider_id}/{model} is not a model of {here}; name one with --model: {}", labels());
    };
    let listed = |names: Vec<&str>| if names.is_empty() { "none".into() } else { names.join(", ") };
    let level = effort.as_deref().or(own).filter(|effort| choice.efforts.iter().any(|known| known == effort));
    if let (true, Some(wanted), None) = (strict, effort, &level) {
        let levels = listed(choice.efforts.iter().map(|effort| &**effort).collect());
        refuse!("{provider_id}/{model} has no \"{wanted}\" level on {here}; expected {levels}");
    }
    let tier = speed.as_ref().filter(|_| *strict).map(|wanted| {
        tier(&choice.speeds, wanted).map(|tier| tier.id.clone()).ok_or_else(|| {
            let tiers = listed(choice.speeds.iter().map(|tier| &*tier.id).collect());
            Error::Refused(format!("{provider_id}/{model} has no \"{wanted}\" tier on {here}; expected {tiers}"))
        })
    });
    let effort = level.map(Into::into).or_else(|| choice.default_effort.clone());
    Ok(Chosen { model: Some(choice.model.clone()), effort, speed: tier.transpose()?, ..chosen })
}

/// What could run here for a conversation of another machine.
pub async fn catalog(app: &'static App, from: Member, of: Of) -> Result<Models> {
    let stand_in = app.read(|view| {
        admit(view, &from)?;
        Ok(Thread { model: of.model, ..stand_in(view, &of.provider_id, String::new())? })
    })?;
    models::known(app, &stand_in, |_| false).await
}

/// A child here of a conversation of the machine that asks.
fn own(db: &Db, from: &Member, parent: ThreadId, child: ThreadId, method: &str) -> Result<Guest> {
    let is_its_own = |guest: &Guest| guest.machine == from.card.core_id && guest.parent == parent;
    match super::guest(db, child)?.filter(is_its_own) {
        Some(guest) => Ok(guest),
        None => refuse!("{method}.childId: {child} is no subagent of {parent} here"),
    }
}

/// Stops a child, unless its parent already asked something later of it. Says whether it had something to do.
fn halt(tx: &mut Tx, child: ThreadId, seq: i64, silent: bool, step: bool) -> Result<bool> {
    let guest = tx.get::<Guest>(child)?;
    if seq <= guest.stop {
        return Ok(false);
    }
    let works = is_at_work(&tx.get(child)?) || !turns::active(tx, child)?.is_empty();
    let silent = if silent { Some(tx.now) } else { guest.silent };
    let last = if step { turns::last_work(tx, child)? } else { None };
    let ended = last.map(|turn| (seq, turn.id)).or(guest.ended);
    tx.put(&Guest { stop: seq, silent, ended, ..guest })?;
    unread(tx, child)?;
    turns::stop_all(tx, child)?;
    Ok(works)
}

pub async fn stop(app: &'static App, from: Member, Stops { stops }: Stops) -> Result<Stopped> {
    app.write(|tx| {
        let mut done = Stopped { stopped: 0, applied: vec![] };
        for stop in stops {
            let read = serde_json::from_str::<Stop>(stop.get()).map_err(|error| Error::Invalid(error.to_string()));
            let known = read.and_then(|it| own(tx, &from, it.parent_id, it.child_id, "delegation.stop").map(|_| it));
            // One that nobody has here is nobody to stop.
            let Stop { key, seq, child_id, retire, silent, workflow, .. } = match known {
                Ok(stop) => stop,
                Err(error) => {
                    log!("stop from {}: {}", from.card.name, error.problem().message);
                    continue;
                }
            };
            done.stopped += u32::from(halt(tx, child_id, seq, silent, workflow)?);
            if retire && !tx.get::<Thread>(child_id)?.archived {
                threads::archive(tx, ArchiveParams { thread_id: child_id, archived: None, only_if_idle: false })?;
            }
            done.applied.push(key);
        }
        Ok(done)
    })
}

/// A parent tells its child something, or answers it.
pub async fn letter(app: &'static App, from: Member, words: Words) -> Result<Receipt> {
    let Words { parent_id: parent, child_id: child, request_id, text, origin, seq, last, earlier_stops } = words;
    app.write(|tx| {
        admit_guest(tx, &from, &own(tx, &from, parent, child, "delegation.letter")?)?;
        for before in earlier_stops.into_iter().chain([last]) {
            if let Some(seq) = before.stop {
                halt(tx, child, seq, before.silent_stop == Some(true), before.workflow_stop == Some(true))?;
            }
        }
        let is_words =
            matches!(origin, Origin::Agent | Origin::User) && !request_id.is_empty() && request_id.len() <= 128;
        if !is_words || !(1..=LONGEST).contains(&text.chars().count()) {
            refuse!("delegation.letter.text: expected 1 to {LONGEST} characters of an agent or a user");
        }
        let name = format!("far:{parent}:{request_id}");
        if let Some(known) = letters::find(tx, &name)? {
            if known.text != text || known.to.thread_id != child {
                refuse!("delegation.letter.requestId was already used for different content");
            }
            return Ok(receipt(known));
        }
        let guest = tx.get::<Guest>(child)?;
        if seq.is_some_and(|seq| guest.stop > seq) {
            refuse!(
                "delegation.letter: a stop asked after this instruction ended it; send it again to resume the subagent"
            );
        }
        let to = tx.get::<Thread>(child)?;
        if to.archived {
            refuse!("delegation messages require unarchived threads");
        }
        let letter = letters::of_team(tx, name, origin, &to, &to, text)?;
        let from = Correspondent {
            core_id: guest.machine,
            machine: guest.name,
            thread_id: parent.into(),
            title: guest.title,
            status: ThreadStatus::Idle,
            project: Some(guest.project),
            ..letter.from
        };
        let letter = Letter { from, ..letter };
        Ok(receipt(give(tx, child, letter)?))
    })
}

fn receipt(letter: Letter) -> Receipt {
    let is_read = letter.status == LetterStatus::Delivered;
    let status = if is_read { "delivered" } else { "received" };
    Receipt { id: letter.id, status: status.into(), answered: letter.answered }
}

pub async fn read(app: &'static App, from: Member, asked: Page) -> Result<ResultPage> {
    let Page { parent_id, child_id, turn_id, offset, limit } = asked;
    app.read(|view| {
        own(view, &from, parent_id, child_id, "delegation.read")?;
        view::page(view, child_id, turn_id, offset, limit)
    })
}

/// Whether the parent of a child wants it to go on, now that its plan is back. `None` where its machine is away.
pub async fn is_wanted(app: &'static App, child: ThreadId) -> Option<bool> {
    let asked = async {
        let (to, asked) = app.read(|view| {
            let guest = view.get::<Guest>(child)?;
            let to = group::member(view, &guest.machine)?;
            admit_guest(view, &to, &guest)?;
            Ok((to, GoesOn { parent_id: guest.parent, child_id: child, stop: guest.stop }))
        })?;
        operations::ask::<operations::Resume>(app, &to, &asked).await
    };
    match asked.await {
        Ok(answer) => Some(answer.allowed),
        Err(Error::Unavailable(_)) => None,
        Err(error) => {
            log!("subagent {child} after its limit: {}", error.problem().message);
            Some(false)
        }
    }
}

/// Asked where the parent is, by a child that waited for its plan: whether it still is to go on.
pub async fn goes_on(app: &'static App, from: Member, asked: GoesOn) -> Result<Allowed> {
    let GoesOn { parent_id: root, child_id, stop } = asked;
    app.read(|view| {
        let is_its_own = |away: &Away| away.machine == from.card.core_id && away.stop.is_none_or(|it| it.seq <= stop);
        let is_there = super::of(view, root, child_id)?.is_some_and(|away| away.work.is_none() && is_its_own(&away));
        let is_open = view.find::<Thread>(root)?.is_some_and(|parent| !parent.archived);
        let config = Config::of(view, root)?;
        Ok(Allowed { allowed: is_there && is_open && config.enabled && !config.paused })
    })
}
