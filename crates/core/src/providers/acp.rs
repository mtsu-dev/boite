//! What an agent of the Agent Client Protocol starts with, besides what each agent does.

use crate::{
    App,
    error::Result,
    settings::{compaction, limit, settings},
    store::Db,
    turns,
};
use agents::{Compaction, Session};
use api::{
    ThreadId,
    threads::{PermissionMode, Thread},
};

pub fn complete(app: &App, db: &Db, thread: &Thread, session: &mut Session) -> Result<()> {
    let rules = compaction(&settings(db)?, thread);
    // Whoever has a seat in a council that plans is asked for an opinion, and changes nothing.
    session.strict = thread.council_id.is_some() && session.permission_mode == PermissionMode::Plan;
    session.spent = spent(db, thread.id, thread.session_generation)?;
    session.summary = turns::in_words(app, db, thread)?;
    session.compaction =
        Some(Compaction { tokens: limit(&rules), background: rules.background_compaction, ..Compaction::default() });
    Ok(())
}

const SPENT: &str = "SELECT sum(cost) FROM turns INDEXED BY turns_charged
    WHERE thread = ?1 AND data ->> '$.execution.sessionGeneration' = ?2 AND cost IS NOT NULL";

/// What the agent's conversation cost so far in dollars.
fn spent(db: &Db, thread: ThreadId, generation: u64) -> Result<Option<f64>> {
    Ok(db.one::<Option<f64>>(SPENT, (thread, generation.cast_signed()))?.flatten())
}

#[cfg(test)]
mod tests {
    use super::{Db, SPENT};

    #[test]
    fn what_a_conversation_cost_opens_none_of_its_turns() {
        let db = Db::empty();
        assert!(!db.opens(SPENT, "turns"));
        assert!(db.opens("SELECT sum(cost) FROM turns WHERE thread = ?1", "turns"));
    }
}
