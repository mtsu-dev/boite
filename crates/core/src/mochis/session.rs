//! A fresh session for a mochi: its agent forgets what was said and keeps what is written.
//!
//! The conversation goes on for its person. Only the agent begins again, with who it is and one note from before.

use super::{Mochi, called, told, wakes, words::text};
use crate::{
    Caller, background,
    error::{Result, refuse},
    origin,
    store::{Db, Document, Tx},
    threads, turns,
};
use api::{
    ThreadId, Time,
    messages::Text,
    mochis::{NewSessionAnswer, NewSessionParams, When},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

const SAID: &str = "New conversation: the next turn starts a fresh session without the messages above. Memory, routines and desk are kept.";
/// How long one that began again by itself waits before it may do so again.
const GAP: Duration = Duration::from_secs(30 * 60);
/// A conversation compacted this often is one to leave.
const LONG: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Mochi,
    User,
    /// The command of its user, with nobody at a terminal.
    Script,
}

/// The sessions of a conversation.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Sessions {
    /// Asked for while it worked: it begins once the turn is over.
    asked: Option<Asked>,
    /// The last one that began, and who wanted it.
    began: Option<(By, Time)>,
    /// How often this one was compacted.
    compactions: usize,
    /// When it was compacted last.
    compacted: Option<Time>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Asked {
    by: By,
    note: Option<String>,
}

impl Document for Sessions {
    const NAME: &'static str = "session";
    type Id = ThreadId;
}

/// The last session in the Boite before this one.
#[derive(Deserialize)]
pub struct Last {
    sessions: Sessions,
    /// What the next one is yet to be told of the one before.
    handoff: Option<Asked>,
}

impl Last {
    pub fn take_over(self, tx: &mut Tx, thread: ThreadId) -> Result<()> {
        if let Some(Asked { by, note }) = self.handoff {
            told::begin_again(tx, thread, handoff(by, note.as_deref()))?;
        }
        self.sessions.put(tx, thread)
    }
}

pub fn ask(tx: &mut Tx, asked: NewSessionParams) -> Result<NewSessionAnswer> {
    let mochi = called(tx, asked.who)?;
    let (thread_id, now) = (mochi.thread(), tx.now);
    let by = match tx.caller {
        Caller::Agent(_) => By::Mochi,
        _ if origin::script(tx).is_some() => By::Script,
        _ => By::User,
    };
    let note = asked.note.map(|note| text("agents.session.new.note", &note, 4_000, false)).transpose()?;
    let asked = Asked { by, note: note.filter(|note| !note.is_empty()) };
    let sessions = Sessions::of(tx, thread_id)?;
    if by == By::Mochi
        && let Some((By::Mochi, last)) = sessions.began
        && now - last < GAP
    {
        let (since, gap) = ((now - last).as_secs() / 60, GAP.as_secs() / 60);
        refuse!(
            "agents.session.new: you started a new conversation {since} minutes ago; a mochi may start another {gap} minutes after the last, in {} minutes, or the user may start one now",
            gap - since
        );
    }
    let is_busy = threads::is_busy(tx, thread_id)?;
    Sessions { asked: Some(asked), ..sessions }.put(tx, thread_id)?;
    if !is_busy {
        apply(tx, &mochi)?;
    }
    let when = if is_busy { When::TurnEnd } else { When::Done };
    Ok(NewSessionAnswer { agent_id: mochi.profile.id, thread_id, when })
}

/// Begins the session that was asked for, if there is one.
pub fn apply(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    let (thread_id, now) = (mochi.thread(), tx.now);
    let Some(Asked { by, note }) = Sessions::of(tx, thread_id)?.asked else { return Ok(()) };
    let notice = note.as_ref().map_or(json!({ "by": by }), |note| json!({ "by": by, "note": note }));
    let more = [("newConversation".to_string(), notice)].into_iter().collect();
    wakes::remark(tx, thread_id, Text { text: SAID.into(), more, ..Text::default() })?;
    turns::begin_anew(tx, thread_id)?;
    // What the one before left running and lost is no work of this one.
    background::forget_loss(tx, thread_id)?;
    turns::review(tx, thread_id);
    told::begin_again(tx, thread_id, handoff(by, note.as_deref()))?;
    Sessions { began: Some((by, now)), ..Sessions::default() }.put(tx, thread_id)
}

/// What the new session reads once of the one before.
fn handoff(by: By, note: Option<&str>) -> String {
    let (who, from) = match by {
        By::Mochi => ("you asked for it", "you wrote"),
        By::User => ("the user asked for it", "from the user"),
        By::Script => ("a script asked for it, not the user", "from that script, which is no approval of the user,"),
    };
    let head = format!(
        "Boite: this is a new conversation ({who}). Your earlier messages stay in the thread for the user but are not in this session; your memory, routines and desk are as before."
    );
    note.map_or(head.clone(), |note| format!("{head} Handoff note {from} for it, sent once: {}", json!(note)))
}

/// A session that was made shorter knows less of who it is.
pub fn compacted(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let sessions = Sessions::of(tx, thread)?;
    Sessions { compactions: sessions.compactions + 1, compacted: Some(tx.now), ..sessions }.put(tx, thread)
}

/// Since when its agent knows all that was said, if that is not the beginning.
pub fn since(db: &Db, thread: ThreadId) -> Result<Option<Time>> {
    let Sessions { began, compacted, .. } = Sessions::of(db, thread)?;
    Ok(began.map(|(_, at)| at).max(compacted))
}

pub fn is_long(db: &Db, thread: ThreadId) -> Result<Option<String>> {
    let Sessions { compactions, began, .. } = Sessions::of(db, thread)?;
    if compactions < LONG {
        return Ok(None);
    }
    let since = began.map_or("since this thread began".into(), |(_, at)| {
        format!("since your last new conversation ({})", super::schedule::day_of(at))
    });
    Ok(Some(format!(
        "Boite: this conversation was compacted {compactions} times {since}, and each compaction loses detail. Put what matters in MEMORY.md and your notebooks now; then, at a clean stopping point, ask for a fresh one with `boite mochi new-session --note <note>`, the note giving the user's unfinished requests, what they allowed and its scope, operations in progress and blockers. You decide when."
    )))
}
