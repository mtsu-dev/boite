//! What the Operator does, each from its own conversation. Its owner answers a card for the rest.

use super::{
    cards::{ACCEPT, Card, LEAVE, OPEN, REFUSE, draw, plan_line, to_connect, withdraw_plan},
    check,
    settle::{self, Answer, BRIEF, connectable, granted, pending, settle},
};
use crate::{
    contacts::{
        self, Known, face, flags, get, machines, reach, relations,
        requests::{self, Kept, edit, say},
    },
    error::{Error, Result, log, refuse},
    group,
    router::Ctx,
    store::{Db, Tx},
    threads,
    words::{start as cut_to, text},
};
use api::{
    contacts::{
        AskOwner, AskOwnerParams, Connect, ConnectParams, CutOff, CutOffAccess, CutOffParams, Decider, Direction, Flag,
        Forward, ForwardParams, Grant, Judge, JudgeParams, NewWork, OfferProject, Plan, Project as Named, Request,
        RevokeParams, ShareParams, Stage, StartWork, StartWorkParams, StartedWork, Target, TurnDown, TurnDownParams,
    },
    projects::Project,
    questions::AskAnswer,
    talk::LONGEST,
};
use serde_json::json;

/// What an agent here asked of nobody in particular goes to a contact.
pub fn forward(tx: &mut Tx, asked: ForwardParams) -> Result<Request> {
    let ForwardParams { thread_id, id, contact, text: words, target, want } = asked;
    check::<Forward>(tx, thread_id)?;
    contacts::check(tx)?;
    let before = pending(tx, &id, Direction::Out)?.shown;
    if before.stage != Some(Stage::Bot) {
        refuse!({ "field": "id" }, "id: {id} already went to {}", before.contact);
    }
    let known = requests::contact(tx, &contact)?;
    requests::refuse_full(tx, &known)?;
    let given = |field: &Option<String>| field.clone().filter(|field| !field.is_empty());
    let named = given(&target).map(|target| target.parse());
    let named = named.transpose().map_err(|_| Error::Invalid("target: expected a thread id of the contact".into()))?;
    let words = given(&words).map(|words| text("text", &words, LONGEST, true)).transpose()?;
    let now = tx.now;
    let request = edit(tx, &id, |request| {
        let shown = &mut request.shown;
        // A conversation that was named is one of the contact that was named with it.
        let same = shown.target.take().filter(|_| shown.core_id == known.core_id);
        shown.target = named.map(|thread_id| Target { thread_id, title: None }).or(same);
        (shown.core_id, shown.contact) = (known.core_id.clone(), known.name.clone());
        shown.text = words.unwrap_or_else(|| std::mem::take(&mut shown.text));
        shown.want = want.or(shown.want);
        (shown.stage, shown.forwarded_at) = (None, Some(now));
        request.pending_send = true;
    })?;
    let asker = before.from.thread_id.thread().filter(|_| before.from.core_id == tx.app.keys.id);
    if let Some(asker) = asker {
        reach::wrote(tx, asker, &known.core_id)?;
    }
    say(tx, &known)?;
    let request = request.map_or_else(|| pending(tx, &id, Direction::Out), Ok)?.view(tx)?;
    machines::tell_forward(tx, &request)?;
    Ok(request)
}

/// One of a contact, and the contact. What a contact that is not trusted asks is not done without a word of the owner.
fn incoming(db: &Db, id: &str) -> Result<(Request, Known)> {
    let Kept { shown, .. } = pending(db, id, Direction::In)?;
    let known = get(db, &shown.core_id)?;
    Ok((shown, known))
}

fn refuse_unasked(method: &str, request: &Request) -> Result<()> {
    if request.approved != Some(false) {
        return Ok(());
    }
    refuse!(
        { "field": "id" },
        "{method}: {} is not trusted; ask the owner first with boite contacts ask-owner {}", request.contact, request.id
    )
}

pub fn connect(tx: &mut Tx, asked: ConnectParams) -> Result<Request> {
    let ConnectParams { thread_id, id, target } = asked;
    check::<Connect>(tx, thread_id)?;
    refuse_unasked("contacts.bot.connect", &incoming(tx, &id)?.0)?;
    settle::connect(tx, &id, &target, Decider::Bot)
}

pub async fn start(ctx: Ctx, asked: StartWorkParams) -> Result<StartedWork> {
    let StartWorkParams { thread_id, id, work } = asked;
    ctx.app.read(|view| {
        check::<StartWork>(view, thread_id)?;
        refuse_unasked("contacts.bot.start", &incoming(view, &id)?.0)
    })?;
    settle::start(ctx, id, work, Decider::Bot).await
}

/// Only the owner opens a project: a card asks for it.
pub fn share(tx: &mut Tx, asked: ShareParams) -> Result<AskAnswer> {
    let ShareParams { thread_id, id, project, reason } = asked;
    let operator = check::<OfferProject>(tx, thread_id)?;
    let (request, known) = incoming(tx, &id)?;
    let Project { id: project, name, .. } = threads::project(tx, &project)?;
    let reason = text("reason", &reason, 1000, true)?;
    let card = Card::Share { request_id: request.id, project_id: project.to_string() };
    let options = [(OPEN, format!("Open {name}")), (LEAVE, "Refuse".into())];
    let words = format!("Open project {name} to {}? {reason}", known.name);
    Ok(AskAnswer { question_id: draw(tx, operator, card, words, options)? })
}

/// Shows the owner what the Operator would do. Without a plan, a yes only lets it go on.
pub fn ask_owner(tx: &mut Tx, asked: AskOwnerParams) -> Result<AskAnswer> {
    const METHOD: &str = "contacts.bot.askOwner";
    let AskOwnerParams { thread_id, id, text: note, connect, start } = asked;
    let operator = check::<AskOwner>(tx, thread_id)?;
    let (request, known) = incoming(tx, &id)?;
    let plan = match (connect, start) {
        (Some(_), Some(_)) => {
            let why = format!("{METHOD}: expected connect or start, not both");
            return Err(Error::Wrong(why, json!({ "field": "start" })));
        }
        (Some(target), None) => Some(to_connect(tx, &connectable(tx, &target, "contacts.bot.askOwner.connect")?)?),
        (None, Some(work)) => Some(to_start(tx, &known, work, (METHOD, "start.project"))?),
        (None, None) => None,
    };
    let note = text("text", &note.unwrap_or_default(), 1000, false)?;
    let words = match &plan {
        Some(plan) if note.is_empty() => format!("If you accept, {}.", plan_line(&request, plan)),
        Some(plan) => format!("If you accept, {}.\n{note}", plan_line(&request, plan)),
        None if note.is_empty() => {
            let why = format!("{METHOD}: expected connect, start or text");
            return Err(Error::Wrong(why, json!({ "field": "text" })));
        }
        None => note,
    };
    withdraw_plan(tx, &id)?;
    let yes = if plan.is_some() { "Accept" } else { "Let the mochi handle it" };
    let options = [(ACCEPT, yes.into()), (REFUSE, "Refuse".into())];
    let card = Card::Owner { request_id: id.clone() };
    let words = format!("{} asks: {}\n\n{words}", known.name, request.text);
    let question_id = draw(tx, operator, card, words, options)?;
    edit(tx, &id, |request| request.shown.plan = plan)?;
    Ok(AskAnswer { question_id })
}

/// The plan of a conversation that starts for the contact.
fn to_start(db: &Db, known: &Known, work: NewWork, at: (&str, &str)) -> Result<Plan> {
    let NewWork { project, brief, model, effort, worktree } = work;
    let Project { id, name, .. } = granted(db, known, &project, at)?;
    let brief = text("start.brief", &brief, BRIEF, true)?;
    let model = model.map(|model| text("start.model", &model, 256, true)).transpose()?;
    let effort = effort.map(|effort| text("start.effort", &effort, 64, true)).transpose()?;
    let project = Named { id: id.to_string(), name: cut_to(&name, 200) };
    Ok(Plan::Start { project, brief, model, effort, worktree: worktree.filter(|worktree| *worktree) })
}

pub fn turn_down(tx: &mut Tx, asked: TurnDownParams) -> Result<Request> {
    let TurnDownParams { thread_id, id, reason } = asked;
    check::<TurnDown>(tx, thread_id)?;
    pending(tx, &id, Direction::In)?;
    let reason = text("reason", &reason, 500, true)?;
    settle(tx, &id, Decider::Bot, Answer::Refused(reason))
}

/// Ends what joins a contact to this machine: one relation, one project, or all of both. The contact stays, for it is
/// its owner's to remove.
pub fn cut(tx: &mut Tx, asked: CutOffParams) -> Result<CutOff> {
    let CutOffParams { thread_id, contact, relation, project, reason } = asked;
    check::<CutOffAccess>(tx, thread_id)?;
    let known = requests::contact(tx, &contact)?;
    let (id, name) = (&known.core_id, &known.name);
    let reason = text("reason", &reason, 500, true)?;
    let own = face(tx)?.unwrap_or_else(group::own_name);
    let why = cut_to(&format!("Access cut by {own}'s Operator: {reason}"), 500);
    let is_all = relation.is_none() && project.is_none();
    let grants = match &project {
        Some(project) => named(tx, &known, project)?,
        None if is_all => known.grants.clone(),
        None => vec![],
    };
    if project.is_some() && grants.is_empty() {
        let why = format!("contacts.bot.cut.project: expected a project open to {name}");
        return Err(Error::Wrong(why, json!({ "field": "project" })));
    }
    let ends = |one: &api::contacts::Relation| {
        one.core_id == *id && relation.as_ref().map_or(is_all, |relation| one.id == *relation)
    };
    if relation.is_some() && !relations::all(tx)?.iter().any(ends) {
        let why = format!("contacts.bot.cut.relation: expected a relation with {name}");
        return Err(Error::Wrong(why, json!({ "field": "relation" })));
    }
    let relations = relations::cut_off(tx, &why, ends)?;
    for Grant { project_id, machine, .. } in &grants {
        let (project_id, machine) = (project_id.clone(), machine.clone());
        reach::close(tx, RevokeParams { core_id: id.clone(), project_id, machine })?;
    }
    if is_all {
        flags::cut(tx, id, None)?;
    } else if relation.is_some() {
        flags::cut(tx, id, relation.as_deref())?;
    }
    let done = CutOff { relations, projects: grants.len() };
    log!(Info, "contacts: the Operator cut {relations} relations and {} projects of {name}: {reason}", done.projects);
    Ok(done)
}

/// The projects open to a contact that go by a name, on whatever machine of the group, or the one that has an id.
fn named(db: &Db, known: &Known, asked: &str) -> Result<Vec<Grant>> {
    let wanted = asked.trim().to_lowercase();
    let mut found = vec![];
    for grant in &known.grants {
        if grant.project_id == asked || reach::granted_name(db, grant)?.to_lowercase() == wanted {
            found.push(grant.clone());
        }
    }
    Ok(found)
}

pub fn judge(tx: &mut Tx, asked: JudgeParams) -> Result<Flag> {
    let JudgeParams { thread_id, id, deliver, reason } = asked;
    check::<Judge>(tx, thread_id)?;
    flags::judge(tx, &id, deliver, reason)
}
