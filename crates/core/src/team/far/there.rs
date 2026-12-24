//! What a parent here asks of the machine where its child works, or is to.
//!
//! A child is written down before its machine is asked for it, so nothing that happens in between loses it: the machine
//! starts one for a request, however often it comes, and tells of it by itself.

use super::{
    Away, Wish, ask, hear, moved, named, next, steps,
    steps::Work,
    unread,
    wire::{Asked, Before, Lookup, Of, Page, Parent, Route, Start, Started, Words},
};
use crate::{
    App, Caller,
    error::{Error, Result, refuse},
    group::{self, Member, ask as operations},
    hub::ClientId,
    letters,
    mochis::{self, afar},
    projects,
    router::Ctx,
    store::{Db, Document, Row, Tx, View},
    team::{
        asking::made,
        chosen::{self, Chosen},
        spawn::{Wanted, is_open, may_spawn},
    },
    titles, token, turns, words,
    workflows::StepOf,
};
use api::{
    ThreadId, Time,
    letters::{Address, Letter, LetterStatus, Origin},
    team::{Child, Config, Models, ResultPage, ResultParams, ResultRef, SendParams, SpawnParams},
    threads::Thread,
};
use serde::Serialize;

/// Who asks for a child: an agent or a person, or the run of a step.
pub struct By {
    pub caller: Caller,
    pub client: Option<ClientId>,
    pub step: Option<StepOf>,
}

impl By {
    fn parent(&self, db: &Db, root: ThreadId) -> Result<Thread> {
        if self.step.is_some() { steps::root(db, root) } else { may_spawn(db, self.caller, root) }
    }
}

/// Starts a child of `asked` on another machine, or gives the one that this request already started.
pub async fn spawn(ctx: Ctx, asked: SpawnParams, machine: &str) -> Result<Child> {
    let by = By { caller: ctx.caller, client: Some(ctx.client), step: None };
    start(ctx.app, by, asked, machine).await?.shown()
}

pub async fn start(app: &'static App, by: By, asked: SpawnParams, machine: &str) -> Result<Away> {
    let root = asked.thread_id;
    let id = format!("{root}:{}", asked.request_id);
    let (to, known) =
        app.read(|view| Ok((named(view, machine, "delegation.spawn")?, view.find::<Away>(id.clone())?)))?;
    let print = print(&asked, &to)?;
    let is_retry = known.is_some();
    if let Some(known) = known {
        if known.print != print {
            refuse!("requestId already used for different content");
        }
        if known.child.is_some() && known.state.is_some() {
            return Ok(known);
        }
    }
    let parent = app.read(|view| view.get::<Thread>(root))?;
    let project = app.read(|view| of_mochi(view, &parent, &by, &asked))?;
    if let (true, Some(_)) = (is_retry, &project) {
        // Nothing starts by this, whatever became of its rights since.
        let receipt = Asked::Lookup(Lookup {
            lookup: true,
            parent_id: root,
            request_id: asked.request_id.clone(),
            fingerprint: print.clone(),
        });
        let wish = Wish { what: "recover a subagent", ..starting(&to) };
        if let Some(started) = ask::<operations::Start>(app, &to, &receipt, wish).await? {
            return accept(app, &to, id, root, started);
        }
    }
    app.read(|view| by.parent(view, root))?;
    let SpawnParams {
        task,
        title,
        request_id,
        context,
        worktree,
        project: asked_project,
        profile_id,
        model,
        effort,
        speed,
        ..
    } = asked;
    let wanted = Wanted { profile_id, model, effort, speed, ..Wanted::default() };
    let (route, profile) = route(app, &parent, &to, &wanted).await?;
    if let Some(project) = &project {
        afar::may_delegate(app, root, machine, project).await?;
        app.read(|view| {
            by.parent(view, root)?;
            mochis::may_run_afar(view, root, &route.provider_id, route.model.as_deref())
        })?;
    }
    let title = title.or_else(|| titles::from_prompt(&task)).unwrap_or_default();
    let own = app.read(|view| projects::of(view, &parent))?;
    let from = Parent {
        thread_id: root,
        title: words::start(&parent.title, 200),
        project_id: own.as_ref().map(|own| own.id.to_string()).unwrap_or_default(),
        project: own.map(|own| own.name).unwrap_or_default(),
        incognito: Some(parent.is_private()),
    };
    let away = Away {
        id: id.clone(),
        parent: root,
        request: request_id.clone(),
        print: print.clone(),
        machine: to.card.core_id.clone(),
        name: to.card.name.clone(),
        child: None,
        task: task.clone(),
        title: title.clone(),
        profile,
        state: None,
        at: 0,
        made: Time(0),
        seq: 0,
        stop: None,
        work: by.step.clone().map(|step| Work { step, halted: None, interruption: None, reading: None }),
    };
    let workflow = by.step.is_some().then_some(true);
    app.write_for(by.caller, by.client, |tx| write_down(tx, &by, away))?;
    let start = Start {
        parent: from,
        request_id,
        fingerprint: print,
        task,
        title,
        worktree,
        workflow,
        mochi: project.is_some().then_some(true),
        project: project.or(asked_project),
        context,
        route,
        permission_mode: parent.permission_mode,
    };
    let started = begin(app, &to, id.clone(), start).await?;
    accept(app, &to, id, root, started)
}

/// The other machine has the child of a row.
fn accept(app: &'static App, to: &Member, id: String, root: ThreadId, started: Started) -> Result<Away> {
    app.write(|tx| {
        let away = hear(tx, to, tx.get(id)?, started.child_id, started.at, Some(started.state))?;
        moved(tx, root)?;
        Ok(away)
    })
}

/// The project that a mochi names for its child, which works in no other. Nothing for another conversation.
fn of_mochi(view: &View, parent: &Thread, by: &By, asked: &SpawnParams) -> Result<Option<String>> {
    if mochis::of_thread(view, parent.id)?.is_none() {
        return Ok(None);
    }
    if !afar::is_personal(view, parent.id)? {
        refuse!("delegation.spawn.machine: only a personal mochi delegates to another machine of its group");
    }
    let named = asked.project.as_deref().map(str::trim).filter(|named| !named.is_empty());
    match (named, &by.step) {
        (Some(named), _) => Ok(Some(named.into())),
        (None, Some(_)) => refuse!("delegation.spawn.project: a mochi must name the project in the workflow step"),
        (None, None) => {
            refuse!("delegation.spawn.project: a mochi names the project on that machine with --project")
        }
    }
}

/// The row of a child whose machine was not asked for it yet. The same request may have come twice at once.
fn write_down(tx: &mut Tx, by: &By, away: Away) -> Result<()> {
    by.parent(tx, away.parent)?;
    let known = tx.find::<Away>(away.id())?;
    if turns::made::<ThreadId>(tx, Some(&away.id))?.is_some()
        || known.as_ref().is_some_and(|known| known.print != away.print)
    {
        refuse!("requestId already used for different content");
    }
    if known.is_none() { tx.put(&Away { made: tx.now, ..away }) } else { Ok(()) }
}

fn starting(to: &Member) -> Wish {
    let name = &to.card.name;
    Wish {
        what: "run subagents for another machine",
        lets: "run subagents there",
        why: "what the subagent is for",
        then: format!(
            "; if the subagent started there, boite delegate list shows it once {name} reports it, and the same \
             --request-id answers it"
        ),
    }
}

/// Has the other machine start the child of this row. If it says no, the name of the request is free again.
async fn begin(app: &'static App, to: &Member, id: String, start: Start) -> Result<Started> {
    let answer = ask::<operations::Start>(app, to, &Asked::Start(Box::new(start)), starting(to)).await;
    let error = match answer.and_then(|started| started.ok_or_else(|| unread(to))) {
        Ok(started) => return Ok(started),
        Err(error) => error,
    };
    app.write(|tx| match (&error, tx.find::<Away>(id.clone())?) {
        (Error::Refused(_), Some(away)) if away.child.is_none() => tx.remove::<Away>(id).map(drop),
        _ => group::call(tx, &to.card.core_id),
    })?;
    Err(error)
}

/// What tells one thing that was asked from another.
pub fn short(asked: &impl Serialize) -> Result<String> {
    Ok(token::hash(serde_json::to_string(asked)?))
}

/// What a request asks for, in short.
fn print(asked: &SpawnParams, to: &Member) -> Result<String> {
    let SpawnParams { task, title, profile_id, model, effort, speed, context, worktree, project, .. } = asked;
    short(&(&to.card.core_id, task, title, (profile_id, model, effort, speed), context, worktree, project))
}

/// What a child runs on there, and what its parent calls that. That of its parent is a wish, which the other machine
/// comes as close to as it can. What an agent names is chosen among the models that are there.
pub async fn route(app: &'static App, parent: &Thread, to: &Member, wanted: &Wanted) -> Result<(Route, String)> {
    let config = app.read(|view| Config::of(view, parent.id))?;
    let strict = wanted.model.is_some() || wanted.effort.is_some() || wanted.speed.is_some();
    let chosen = if strict {
        let known = catalog(app, parent, to).await?;
        let there = format!("boite delegate models --machine {}", app.read(|view| called(view, to))?);
        chosen::choose_among(&config, parent, wanted, &known).map_err(|error| match error {
            Error::Refused(reason) => Error::Refused(reason.replace("boite delegate models", &there)),
            error => error,
        })?
    } else {
        chosen::route(&config, parent, wanted, &Models::default())?
    };
    let Chosen { profile_id, provider_id, model, effort, speed, .. } = chosen;
    Ok((Route { provider_id, model, effort, speed, strict }, profile_id))
}

fn called(view: &View, to: &Member) -> Result<String> {
    Ok(super::called(&group::others(view, view.app)?, to))
}

async fn catalog(app: &'static App, parent: &Thread, to: &Member) -> Result<Models> {
    let wish = Wish {
        what: "run subagents on a model chosen from another machine",
        lets: "run subagents there",
        why: "what the subagent is for",
        then: String::new(),
    };
    let of = Of { provider_id: parent.provider_id.clone(), model: parent.model.clone() };
    ask::<operations::Catalog>(app, to, &of, wish).await
}

/// What a child of a conversation here could run on there.
pub async fn models(app: &'static App, root: ThreadId, machine: &str) -> Result<Models> {
    let (parent, to) = app.read(|view| Ok((view.get::<Thread>(root)?, named(view, machine, "delegation.models")?)))?;
    let any_model = app.read(|view| Config::of(view, root))?.any_model != Some(false);
    Ok(Models { any_model, ..catalog(app, &parent, &to).await? })
}

/// Tells a child something, or answers what it asks. A stop that did not arrive yet goes first, and one that is asked
/// from now on is later than this.
pub async fn say(ctx: Ctx, away: Away, asked: SendParams) -> Result<Letter> {
    let SendParams { thread_id: root, to_thread_id: child, text, request_id } = asked;
    let (app, text, key) = (ctx.app, text.trim().to_string(), format!("{root}:{request_id}"));
    let origin = if ctx.caller.is_agent() { Origin::Agent } else { Origin::User };
    let sent = app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if let Some(letter) = made(tx, &key, &text, child)? {
            return Ok(Err(letter));
        }
        let from = tx.get::<Thread>(root)?;
        // Its machine knows whether the child still is.
        if from.archived {
            refuse!("delegation messages require unarchived threads");
        }
        is_open(tx, tx.caller, root)?;
        let to = away.member(tx)?;
        let now = tx.now;
        let away = tx.edit(away.id(), |away: &mut Away| away.seq = next(now, away.seq))?;
        Ok(Ok((to, away)))
    })?;
    let (to, away) = match sent {
        Ok(sent) => sent,
        Err(letter) => return Ok(letter),
    };
    let words = Words {
        parent_id: root,
        child_id: child,
        request_id,
        text: text.clone(),
        origin,
        seq: Some(away.seq),
        last: away.stop.map_or_else(Before::default, |stop| Before {
            stop: Some(stop.seq),
            silent_stop: stop.silent.then_some(true),
            workflow_stop: None,
        }),
        earlier_stops: vec![],
    };
    let receipt = ask::<operations::Steer>(app, &to, &words, steering()).await?;
    app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if let Some(letter) = made(tx, &key, &text, child)? {
            return Ok(letter);
        }
        let now = tx.edit(away.id(), |now: &mut Away| {
            now.stop = now.stop.filter(|stop| stop.retire || Some(stop.seq) != words.last.stop);
        })?;
        let from = tx.get::<Thread>(root)?;
        let letter = Letter {
            to: Address { core_id: now.machine.clone(), thread_id: child.into() },
            to_title: now.thread().transpose()?.map_or(now.title, |thread| thread.title),
            to_project: now.state.as_ref().and_then(|state| state.project.clone()),
            to_machine: now.name,
            // That machine has it, and has its agent read it.
            status: LetterStatus::Delivered,
            answered: receipt.answered,
            ..letters::of_team(tx, letters::name(), origin, &from, &from, text)?
        };
        letters::write(tx, &letter)?;
        turns::remember(tx, Some(&key), &letter.id)?;
        crate::team::changed(tx, root);
        Ok(letter)
    })
}

pub fn steering() -> Wish {
    Wish {
        what: "steer subagents for another machine",
        lets: "steer subagents there",
        why: "what the subagent is for",
        then: "; the same --request-id sends it once".into(),
    }
}

/// A page of what a turn of a child answered.
pub async fn read(app: &'static App, away: Away, asked: ResultParams) -> Result<ResultPage> {
    let to = app.read(|view| away.member(view))?;
    let ResultParams { thread_id: parent_id, agent_id, turn_id, offset, limit } = asked;
    let wish = Wish {
        what: "read subagent results for another machine",
        lets: "read subagent results there",
        why: "what the subagent is for",
        then: "; boite delegate list keeps its last result".into(),
    };
    let page = Page { parent_id, child_id: agent_id, turn_id, offset, limit };
    let page = ask::<operations::Output>(app, &to, &page, wish).await?;
    Ok(ResultPage { result_ref: ResultRef { agent_id, turn_id }, ..page })
}
