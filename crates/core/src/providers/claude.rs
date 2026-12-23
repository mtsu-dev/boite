//! What Claude Code starts with, besides what each agent does.

use crate::{
    error::Result,
    guide,
    settings::{compaction, limit, settings},
    store::Db,
    team, worktrees,
};
use agents::{Compaction, Session};
use api::threads::Thread;
use std::path::Path;

pub fn complete(db: &Db, thread: &Thread, session: &mut Session) -> Result<()> {
    let settings = settings(db)?;
    let rules = compaction(&settings, thread);
    // A person goes on with it, and neither another agent nor a routine.
    let is_led = !team::is_child(db, thread)? && thread.agent_session_id.is_none();
    session.title = thread.title.trim().into();
    session.repeated = worktrees::repeated(Path::new(&thread.cwd));
    session.suggests = settings.prompt_suggestions && is_led;
    session.sums_up = settings.tool_summaries;
    session.attaches = is_led && !session.private && guide::tells_of_pictures(db, thread)?;
    session.is_brief = settings.short_answers;
    session.compaction = Some(Compaction {
        tokens: limit(&rules),
        background: rules.background_compaction,
        summary: rules.compaction_summary,
        ..Compaction::default()
    });
    Ok(())
}
