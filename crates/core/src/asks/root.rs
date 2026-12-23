//! The card of a [command that BoiteOS holds](crate::root), which runs as root if its person allows it.

use super::{Held, decide, request};
use crate::{
    error::{Result, log},
    messages::{self, Place},
    moves,
    root::{self, line, word},
    snooze,
    store::{Db, Tx},
    team, threads, turns,
};
use api::{
    MessageId, RequestId, ThreadId,
    messages::{Decision, Head, MessageState, Part, Role},
    permissions::Permission,
    threads::Thread,
};
use serde_json::json;

/// The tool that such a card names, by which the clients know it.
const TOOL: &str = "RootCommand";

/// Those that the system holds.
fn waiting(db: &Db) -> Result<Vec<Held<Permission>>> {
    db.rows("WHERE data ->> 'is_root' ORDER BY rowid", [])
}

/// Asks the person of the conversation whose agent asked, unless nobody there could answer.
pub fn open(tx: &mut Tx, held: &root::Held) -> Result<()> {
    // The system says it again on a new connection.
    if waiting(tx)?.iter().any(|known| known.ask == held.id) {
        return Ok(());
    }
    let thread = held.boite_thread.parse::<ThreadId>().ok().map(|id| tx.find::<Thread>(id)).transpose()?.flatten();
    let Some(thread) = thread else {
        // Another core of this machine may have it, and would lose its card to an answer.
        log!("the root command {} is for a conversation that is not here", held.id);
        return Ok(());
    };
    let is_refused = thread.archived || moves::refuse_locked(&thread).is_err() || team::is_unattended(tx, thread.id)?;
    let Some(turn) = turns::shown_last(tx, thread.id)?.filter(|_| !is_refused) else {
        root::answer(tx, &held.id, false);
        return Ok(());
    };
    let root::Held { argv, cwd, timeout_secs, cwd_shared, thread: sandbox, .. } = held;
    // First, for a narrow card leaves out the end.
    let warning = "Another account than root can change that folder, so what it holds may differ when it runs. ";
    let (warning, place) = (if *cwd_shared { warning } else { "" }, word(cwd));
    let asked = Permission {
        id: RequestId::new(),
        thread_id: thread.id,
        turn_id: turn.id,
        tool_name: TOOL.into(),
        input: json!({
            "command": line(argv), "argv": argv, "cwd": cwd, "cwd_shared": cwd_shared, "timeout_secs": timeout_secs,
            "sandbox": sandbox,
        }),
        description: Some(format!(
            "{warning}As root on this machine, from {place}, for at most {timeout_secs} s. It runs once, only if you \
             allow it."
        )),
        created_at: tx.now,
        folder: None,
    };
    let part = Part::Permission {
        request_id: asked.id,
        tool_name: asked.tool_name.clone(),
        decision: None,
        unanswered: None,
        started_at: Some(tx.now),
        finished_at: None,
    };
    let (role, state) = (Role::Assistant, MessageState::Complete);
    let head = Head { id: MessageId::new(), thread_id: thread.id, turn_id: turn.id, role, state, created_at: tx.now };
    let place = Place { message: messages::add(tx, head, &[part])?, index: 0 };
    request(tx, Held { asked, ask: held.id.clone(), place, path: None, is_root: true })?;
    count(tx, thread.id)?;
    snooze::end(tx, thread.id)
}

/// The system holds this one no longer, or none of them.
pub fn close(tx: &mut Tx, id: Option<&str>) -> Result<()> {
    for held in waiting(tx)?.iter().filter(|held| id.is_none_or(|id| held.ask == id)) {
        decide(tx, held, Decision::Deny, true)?;
        count(tx, held.asked.thread_id)?;
    }
    Ok(())
}

/// What an agent left running may ask too, in a conversation at rest: that one waits for nobody.
fn count(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    if turns::has_running(tx, thread)? { threads::count_asks(tx, thread) } else { Ok(()) }
}
