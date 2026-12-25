//! A council starts: what was asked for, then the salon, the members and their first round in one change.

use super::{
    begin,
    seats::{Seats, seats},
};
use crate::{
    error::{Error, Result, refuse},
    messages, moves,
    requests::Request,
    router::Ctx,
    store::{Db, Tx},
    team::{self, For},
    threads, turns,
    words::{line, start as cut},
};
use api::{
    CouncilId, MessageId, ThreadId,
    accounts::Account,
    council::{Council, LONGEST, MEMBERS, Member, REQUEST, ROLE, StartParams, Status},
    messages::{Head, MessageState, Part, Role},
    threads::{PermissionMode, Thread, TitleSource},
};
use serde_json::json;

/// One of the best of each agent. Nothing in the lists of models says which one that is. One that its agent no longer
/// lists leaves its place to [another](super::seats).
const DEFAULT: [&str; 3] = ["claude/claude-opus-5-6", "codex/gpt-6.3-astra:medium", "antigravity/gemini-4-neon"];
const MINUTES: u32 = 30;

/// What was asked for, once it makes sense.
pub struct Asked {
    request: String,
    pub models: Vec<String>,
    /// Whether somebody chose those.
    pub named: bool,
    pub effort: Option<String>,
    /// One per model.
    pub roles: Vec<Option<String>>,
    minutes: u32,
}

impl Asked {
    /// The name of a member in a refusal.
    fn what(&self, at: usize) -> String {
        if self.named { format!("models[{at}]") } else { format!("default member {}", self.models[at]) }
    }

    pub fn never(&self, at: usize, why: &str) -> Error {
        let hint = if self.named { "A council member is never replaced" } else { "Name the members with --models" };
        self.unfit(at, &format!("{why}. {hint}."), None)
    }

    /// The members are one value of whoever asks: the refusal names them all as its field, and the member in its sentence.
    pub fn unfit(&self, at: usize, why: &str, expected: Option<&[String]>) -> Error {
        let mut data = json!({ "field": "models", "model": self.models[at] });
        if let Some(expected) = expected {
            data["expected"] = expected.join(", ").into();
        }
        Error::Wrong(format!("{}: {why}", self.what(at)), data)
    }
}

pub async fn start(ctx: Ctx, asked: StartParams) -> Result<Council> {
    let (app, thread) = (ctx.app, asked.thread_id);
    let request = asked.request_id.clone();
    let asked = read(asked)?;
    let said = json!([asked.request, asked.models, asked.effort, asked.roles, asked.minutes]);
    let request = request.map(|name| Request::new(thread, &name, &said)).transpose()?;
    let before = |db: &Db| match &request {
        Some(request) => request.before(db)?.map(|made| super::find(db, &made)).transpose(),
        None => Ok(None),
    };
    if let Some(council) = app.read(|view| before(view))? {
        return Ok(council);
    }
    let parent = app.read(|view| may_start(view, thread))?;
    let seats = seats(app, &parent, &asked).await?;
    app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // The same request may have come twice at once.
        if let Some(council) = before(tx)? {
            return Ok(council);
        }
        let council = open(tx, &may_start(tx, thread)?, asked, seats)?;
        if let Some(request) = &request {
            request.remember(tx, council.id)?;
        }
        Ok(council)
    })
}

/// The words of somebody, if there are some and not too many.
pub fn text(field: &str, text: &str, most: usize) -> Result<String> {
    let text = text.trim();
    match text.chars().count() {
        0 => Err(Error::Invalid(format!("{field}: expected a non-empty string"))),
        count if count > most => Err(Error::Invalid(format!("{field}: {count} characters; the limit is {most}"))),
        _ => Ok(text.into()),
    }
}

/// The start of a text, on one line.
pub fn topic(text: &str, most: usize) -> String {
    cut(&line(text), most)
}

fn read(asked: StartParams) -> Result<Asked> {
    let request = text("request", &asked.request, REQUEST)?;
    let named = asked.models.is_some();
    let models = asked.models.unwrap_or_else(|| DEFAULT.map(String::from).into());
    let models: Vec<_> = models.iter().map(|model| model.trim().to_string()).collect();
    if !MEMBERS.contains(&models.len()) {
        let (least, most) = (MEMBERS.start(), MEMBERS.end());
        return Err(Error::Invalid(format!("models: expected {least} to {most} members, got {}", models.len())));
    }
    let mut roles = vec![None; models.len()];
    for (name, role) in asked.roles.unwrap_or_default() {
        let Some(at) = models.iter().position(|model| model.eq_ignore_ascii_case(name.trim())) else {
            let members = models.join(", ");
            return Err(Error::Invalid(format!("roles: {name} is not a member; the members are {members}")));
        };
        roles[at] = Some(text(&format!("roles.{name}"), &role, ROLE)?);
    }
    let minutes = asked.timeout_minutes.unwrap_or(MINUTES);
    if !(1..=LONGEST).contains(&minutes) {
        return Err(Error::Invalid(format!("timeoutMinutes: expected a whole number from 1 to {LONGEST}")));
    }
    let effort = asked.effort.map(|effort| effort.trim().to_string()).filter(|effort| !effort.is_empty());
    Ok(Asked { request, models, named, effort, roles, minutes })
}

fn may_start(db: &Db, thread: ThreadId) -> Result<Thread> {
    let thread = db.get::<Thread>(thread)?;
    if thread.council_id.is_some() {
        refuse!({ "threadId": thread.id }, "a council salon cannot start a council");
    }
    if team::is_child(db, &thread)? {
        refuse!({ "threadId": thread.id }, "a subagent cannot start a council; ask its parent");
    }
    may_ask(db, &thread, "a council")?;
    Ok(thread)
}

/// Refuses `what` to a conversation whose agent could not read the answers.
pub fn may_ask(db: &Db, parent: &Thread, what: &str) -> Result<()> {
    if parent.archived {
        refuse!({ "threadId": parent.id }, "the thread that asks for {what} is archived");
    }
    moves::refuse_locked(parent)?;
    // As with a workflow, whoever turned subagents off has not turned councils off.
    if team::paused(db, parent.id)?.is_some() {
        refuse!({ "threadId": parent.id }, "this conversation's subagents are paused; resume them before {what}");
    }
    Ok(())
}

/// The council, its salon and its members, and their first round, in one change.
fn open(tx: &mut Tx, parent: &Thread, asked: Asked, seats: Seats) -> Result<Council> {
    let (id, now) = (CouncilId::new(), tx.now);
    let account = tx.get::<Account>(parent.account_id)?;
    let salon = Thread {
        parent_thread_id: Some(parent.id),
        council_id: Some(id),
        title: format!("Council · {}", topic(&asked.request, 100)),
        title_source: TitleSource::User,
        model: parent.model.clone(),
        effort: parent.effort.clone(),
        permission_mode: PermissionMode::Plan,
        incognito_parent: parent.is_private(),
        parent_is_bot: parent.agent_session_id.is_some(),
        ..threads::blank(now, &account, parent.cwd.clone())
    };
    threads::open_new(tx, &salon)?;
    let mut members = vec![];
    for (member, ready) in seats.members {
        let title = topic(&format!("Council · {} · {}", member.name, topic(&asked.request, 60)), 120);
        let child = team::born(tx, parent, ready, title, asked.request.clone(), For::Council(id))?;
        members.push(Member { thread_id: Some(child.id), ..member });
    }
    card(tx, parent, id, &asked.request)?;
    let council = Council {
        id,
        legacy: false,
        request: asked.request,
        parent_thread_id: parent.id,
        salon_thread_id: salon.id,
        round: 0,
        rounds_done: 0,
        status: Status::Running,
        members,
        timeout_minutes: asked.minutes,
        note: None,
        delivered: false,
        round_deadline: None,
        warnings: seats.warnings,
        created_at: now,
        updated_at: now,
        finished_at: None,
        version: 0,
    };
    begin(tx, council, None)
}

/// Shows a council where it was started.
fn card(tx: &mut Tx, parent: &Thread, council_id: CouncilId, request: &str) -> Result<()> {
    let Some(turn) = turns::shown_last(tx, parent.id)? else { return Ok(()) };
    let (id, role, state) = (MessageId::new(), Role::Assistant, MessageState::Complete);
    let head = Head { id, thread_id: parent.id, turn_id: turn.id, role, state, created_at: tx.now };
    messages::publish(tx, head, &[Part::Council { council_id, topic: topic(request, 300) }]).map(drop)
}
