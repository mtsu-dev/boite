//! A pass: work for a mochi in a conversation beside its own, that nobody watches.
//!
//! It is a child, like those of a [`team`](crate::team), with a purpose. It has nobody to ask, it may
//! [read](refuse_call) and not act, its time is bounded, and what it says at its end comes back here, once. Then its
//! conversation is put away. What it changed in the folder of its mochi is [put back](put_back): only the core writes
//! there for it.

use super::{
    Mochi, apart,
    copies::{self, Files},
    mail, memory,
    quotes::Said,
    tidy,
};
use crate::{
    context,
    error::{Error, Result},
    messages,
    providers::models,
    store::{Db, Row, Tx},
    team, threads,
    timers::{self, Timer},
    turns,
};
use api::{
    MailboxId, MochiId, RoutineId, ThreadId, Time, TurnId,
    context::ContextMode,
    mails::SetAside,
    mochis::{Apart, Selection},
    threads::{ArchiveParams, PermissionMode, Thread},
    turns::{Operation, Turn, TurnStatus},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const GUIDE: &str = "You run a mochi's routine apart, for Boite: you look and do not act. Your final answer is collected automatically. Do not message the parent or start subagents.";

/// What one is for, and what it needs at its end.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Purpose {
    /// A routine, away from the conversation of its mochi.
    Routine(RoutineId),
    /// The memory learns from what was `said`. The `first` answer was too long.
    Memory { said: Vec<Said>, first: Option<String> },
    /// The memory is put in order after a day, until then.
    Tidy { said: Vec<Said>, until: Time },
    /// A mail is read before its mochi.
    Sort { mailbox: MailboxId, mail: SetAside },
}

/// One that runs. The row leaves as it ends.
#[derive(Clone, Serialize, Deserialize)]
pub struct Pass {
    pub thread: ThreadId,
    pub mochi: MochiId,
    pub turn: TurnId,
    pub at: Time,
    pub purpose: Purpose,
    /// The notes of its mochi as it read them. For one that may do more than read, all of them, and as the core changed
    /// them since.
    pub files: Files,
}

impl Row for Pass {
    const TABLE: &'static str = "passes";
    const NAME: &'static str = "pass";
    type Id = ThreadId;

    fn id(&self) -> ThreadId {
        self.thread
    }

    fn written(&self, _: String, tx: &mut Tx) {
        tx.mochis_changed();
    }
}

/// How one ended.
pub enum End {
    Answer(String),
    Failed(String),
    /// A person stopped it, or the mochi whose it is.
    Stopped,
}

impl Purpose {
    fn limit(&self) -> Duration {
        let minutes = match self {
            Self::Routine(_) => 20,
            Self::Memory { .. } => 10,
            Self::Tidy { .. } => 15,
            Self::Sort { .. } => 3,
        };
        Duration::from_secs(minutes * 60)
    }

    /// Whether it works as its mochi does, with all of its tools. Another is a question and its answer.
    pub fn acts(&self) -> bool {
        matches!(self, Self::Routine(_))
    }

    /// What one over a memory reads.
    pub fn said(&self) -> &[Said] {
        match self {
            Self::Routine(_) | Self::Sort { .. } => &[],
            Self::Memory { said, .. } | Self::Tidy { said, .. } => said,
        }
    }
}

/// What one runs on that works as its mochi does, or why it cannot.
pub fn ready(tx: &Tx, mochi: &Mochi) -> Result<team::Ready> {
    let parent = tx.get::<Thread>(mochi.thread())?;
    tx.app.providers.get(&parent.provider_id)?.runnable()?;
    let to = Selection { model: parent.model, effort: parent.effort, ..mochi.profile.own.selection.clone() };
    Ok(team::Ready::beside(to, None))
}

/// What one runs on that has no tool, or why it cannot.
pub fn bare(tx: &Tx, mochi: &Mochi) -> Result<team::Ready> {
    let parent = tx.get::<Thread>(mochi.thread())?;
    let provider = tx.app.providers.get(&parent.provider_id)?;
    let (protocol, _) = provider.runnable()?;
    // A small model is enough, if its person lets it use one.
    let small = models::small(tx, &provider, protocol, parent.account_id)?;
    let to = Selection { model: small.clone(), ..mochi.profile.own.selection.clone() };
    let runs_on = match small {
        Some(_) if super::profile::allows(tx, mochi, &mochi.config(), &to)? => (small, None),
        _ => (parent.model, parent.effort),
    };
    let (provider_id, account_id) = (parent.provider_id, parent.account_id);
    bare_on(tx, Selection { provider_id, account_id, model: runs_on.0, effort: runs_on.1, ..to })
}

/// The same, on what somebody chose.
pub fn bare_on(tx: &Tx, to: Selection) -> Result<team::Ready> {
    let provider = tx.app.providers.get(&to.provider_id)?;
    provider.runnable()?;
    let bare = ContextMode {
        label: "custom".into(),
        instructions: false,
        guides: false,
        mcp: false,
        hooks: false,
        tools: Some(vec![]),
        rules: None,
    };
    let has_none = context::check(&provider, &bare).is_ok();
    let mode = if has_none { PermissionMode::DontAsk } else { PermissionMode::Plan };
    Ok(team::Ready::beside(Selection { permission_mode: mode, ..to }, has_none.then_some(bare)))
}

/// Starts one. Its conversation has a title, and a person sees a label in the place of its `prompt`.
pub fn begin(
    tx: &mut Tx,
    mochi: &Mochi,
    purpose: Purpose,
    files: Files,
    ready: team::Ready,
    (title, label): (String, String),
    prompt: String,
) -> Result<Turn> {
    let parent = tx.get::<Thread>(mochi.thread())?;
    let child = team::born(tx, &parent, ready, title, label.clone(), team::For::Pass)?;
    let turn = turns::add_alone(tx, child.id, Operation::Delegation, prompt, &label)?;
    let (at, limit) = (tx.now, purpose.limit());
    tx.put(&Pass { thread: child.id, mochi: mochi.profile.id, turn: turn.id, at, purpose, files })?;
    timers::set(tx, &Timer::Pass(child.id), at + limit)?;
    turns::pump(tx, child.id)?;
    Ok(turn)
}

/// Those of a mochi that run.
pub fn of(db: &Db, mochi: MochiId) -> Result<Vec<Pass>> {
    db.rows("WHERE mochi = ?1 ORDER BY rowid", [mochi])
}

/// Whether one runs in a conversation.
pub fn runs(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(db.find::<Pass>(thread)?.is_some())
}

/// Whether one runs that writes the memory of a mochi.
pub fn writes(db: &Db, mochi: MochiId) -> Result<bool> {
    Ok(of(db, mochi)?.iter().any(|pass| matches!(pass.purpose, Purpose::Memory { .. } | Purpose::Tidy { .. })))
}

pub fn shown(passes: &[Pass]) -> Vec<Apart> {
    let shown = passes.iter().filter_map(|pass| match pass.purpose {
        Purpose::Routine(routine_id) => Some(Apart { thread_id: pass.thread, routine_id, started_at: pass.at }),
        _ => None,
    });
    shown.collect()
}

/// The conversation as whose agent one reads: that of its mochi, while it runs. Any other is itself.
pub fn reader(db: &Db, thread: ThreadId) -> Result<ThreadId> {
    match db.find::<Pass>(thread)? {
        Some(pass) => Ok(db.get::<Mochi>(pass.mochi)?.thread()),
        None => Ok(thread),
    }
}

/// What the agent of one may call: it looks and does not act.
const READS: &[&str] = &[
    "agents.snapshot",
    "agents.brain.get",
    "agents.checkpoints",
    "agents.notebooks.list",
    "resident.view",
    "resident.threads",
    "resident.thread",
    "agent.where",
    "agent.projects",
    "agent.state",
    "agent.settings",
    "threads.capabilities",
    "threads.pullRequests",
    "threads.tasks.get",
    "threads.tasks.set",
    "threads.tasks.change",
    "files.list",
    "files.read",
    "git.status",
    "git.diff",
    "files.changes",
    "files.changeDiff",
    "todos.list",
    "questions.list",
    "browser.command",
];

pub fn refuse_call(db: &Db, from: ThreadId, method: &str) -> Result<()> {
    let Some(pass) = db.find::<Pass>(from)? else { return Ok(()) };
    // It reads what anybody on earth may write to its mochi.
    if matches!(pass.purpose, Purpose::Sort { .. }) {
        return Err(Error::Unauthorized(format!("{method} is refused: who sorts a mail calls nothing and answers")));
    }
    if READS.contains(&method) {
        return Ok(());
    }
    let instead = match method {
        "questions.ask" | "secrets.ask" => {
            "nobody answers a pass: put the question in your report and your mochi asks the user"
        }
        "agents.memory.note" | "agents.routine.save" | "agents.routine.remove" => {
            "put it in your report: your mochi keeps its memory and routines"
        }
        "settings.request" | "agents.settings.request" => "suggest the change in your report: your mochi asks the user",
        _ => "suggest it as the next step in your report: your mochi reads it and acts",
    };
    Err(Error::Unauthorized(format!(
        "{method} is refused in a routine pass run apart, which looks and does not act; {instead}"
    )))
}

/// The turn of one is over, and nothing more comes.
pub fn ended(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let Some(pass) = tx.find::<Pass>(turn.thread_id)? else { return Ok(()) };
    let end = match turn.status {
        TurnStatus::Stopped => End::Stopped,
        TurnStatus::Done => match messages::answer(tx, turn.id)? {
            Some(answer) => End::Answer(answer),
            None => End::Failed("The pass ended with no answer.".into()),
        },
        TurnStatus::Error | TurnStatus::Queued | TurnStatus::Running => {
            End::Failed(turn.error.clone().unwrap_or_else(|| "The pass failed.".into()))
        }
    };
    if let End::Answer(answer) = &end
        && memory::shortens(tx, &tx.get::<Mochi>(pass.mochi)?, &pass, answer)?
    {
        return turns::pump(tx, pass.thread);
    }
    over(tx, &pass, end)
}

/// It took too long.
pub fn late(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let Some(pass) = tx.find::<Pass>(thread)? else { return Ok(()) };
    let minutes = pass.purpose.limit().as_secs() / 60;
    over(tx, &pass, End::Failed(format!("The pass ran past {minutes} minutes and was stopped.")))
}

fn over(tx: &mut Tx, pass: &Pass, end: End) -> Result<()> {
    // First: putting its conversation away stops what still runs there, which would come back here.
    tx.remove::<Pass>(pass.thread)?;
    tx.mochis_changed();
    timers::unset(tx, &Timer::Pass(pass.thread))?;
    threads::archive(tx, ArchiveParams { thread_id: pass.thread, archived: Some(true), only_if_idle: false })?;
    let mochi = tx.get::<Mochi>(pass.mochi)?;
    match &pass.purpose {
        Purpose::Routine(routine) => return apart::ended(tx, &mochi, pass, *routine, end),
        Purpose::Memory { .. } => memory::ended(tx, &mochi, pass, end)?,
        Purpose::Tidy { until, .. } => tidy::ended(tx, &mochi, pass, *until, end)?,
        Purpose::Sort { mailbox, mail: sorted } => return mail::sorted(tx, *mailbox, sorted, &end),
    }
    // What was said meanwhile, and the nights of the other mochis.
    memory::resume(tx, &mochi)?;
    tidy::consider(tx)
}

/// Stops the routines that run apart for a mochi, or for all of them, as their person wants no more of it.
pub fn halt(tx: &mut Tx, mochi: Option<MochiId>) -> Result<()> {
    for pass in tx.rows::<Pass>("WHERE ?1 IS NULL OR mochi = ?1", [mochi])?.iter().filter(|pass| pass.purpose.acts()) {
        turns::stop_all(tx, pass.thread)?;
    }
    Ok(())
}

/// The core wrote a note while passes ran: it is theirs to keep.
pub fn wrote(tx: &mut Tx, mochi: &Mochi, name: &str, text: &str) -> Result<()> {
    for mut pass in of(tx, mochi.profile.id)?.into_iter().filter(|pass| pass.purpose.acts()) {
        pass.files.insert(name.into(), copies::keep(tx.app, mochi.profile.id, text)?);
        tx.put(&pass)?;
    }
    Ok(())
}

/// Undoes what a pass wrote in the folder of its mochi, and says so. What changed while the mochi itself was at work may
/// be its own, and stays.
pub fn put_back(tx: &mut Tx, mochi: &Mochi, pass: &Pass) -> Result<Option<String>> {
    let at_work = "SELECT 1 FROM turns WHERE thread = ?1 AND data ->> 'startedAt' IS NOT NULL
        AND coalesce(data ->> 'finishedAt', ?2) >= ?2 LIMIT 1";
    if tx.one::<i64>(at_work, (mochi.thread(), pass.at))?.is_some() {
        return Ok(None);
    }
    let files = copies::put_back(tx, mochi, &pass.files)?;
    let place = copies::place(tx.app, mochi.profile.id);
    Ok((!files.is_empty()).then(|| {
        format!(
            "The pass wrote in your brain, which it may only read: Boite put back {}. What it wrote is kept in {}.",
            files.join(", "),
            place.display()
        )
    }))
}
