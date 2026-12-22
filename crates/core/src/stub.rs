//! Methods this core does not have yet, with the answer that lets a client do without them.
//!
//! A line leaves when its domain arrives. A method that is not here either is unknown, which a client takes as it
//! takes an older core. These stay unknown on purpose:
//! - `drafts.prepare` and `drafts.release`: a conversation and its worktree of 2,000 files take 100 ms, so nothing is
//!   made before it is asked for. No client asks without the feature `draftPreparation`.
//! - `composer.revision`: a size told ahead of a large box. `composer.updated` always carries the whole box.
//! - `threads.agentShape`, `journal.inspect`: tools for whoever repairs Boite, and `boite journal-check` with them.
//! - `questions.openPage`: `boite ask` opens no page.
//! - `hooks.status`: each agent runs its hooks by itself, and nothing here counts them.
//! - `announcements.translate`: the news stay in the language they were written in.
//!
//! `thread.memory`, `process.muted` and `process.focusPushed` are never told: nothing here stops, mutes or moves the
//! programs of an agent.

use crate::error::{Error, Result, log};
use serde_json::value::RawValue;

const ANSWERS: &[(&str, &str)] = &[
    ("core.desktopUpdateStatus", "null"),
    ("drafts.media", "{}"),
    ("devices.sessions", r#"{"sessions":[],"control":{}}"#),
    ("plugins.list", "[]"),
    ("plugins.ui", "[]"),
    // No service is told which conversation is open.
    ("presence.set", r#"{"active":false,"targets":[]}"#),
    ("sharedProjects.list", "[]"),
    // It has nowhere to send anything to, and says so.
    ("telemetry.configure", TELEMETRY),
    ("telemetry.state", TELEMETRY),
];

const TELEMETRY: &str = r#"{"mode":"off","configured":false,"pendingDeletion":false}"#;

/// What a client expects of a conversation's row and this core does not keep yet.
pub const THREAD: &str = concat!(
    r#"{"promptCache":null"#,
    r#","requestSince":null"#,
    r#","waited":null"#,
    r#","pendingMove":null"#,
    r#","machineMove":null"#,
    r#","moveNote":null"#,
    r#","pendingAnswers":[]"#,
    "}"
);

/// The same, of one that it opens.
pub const SNAPSHOT: &str =
    concat!(r#"{"memoryEvents":[]"#, r#","contactHold":null"#, r#","contactToolsHeld":false"#, "}");

pub fn answer(method: &str) -> Result<&'static RawValue> {
    let Some((_, answer)) = ANSWERS.iter().find(|(name, _)| *name == method) else {
        log!("missing: {method}");
        return Err(Error::Unknown(format!("This version of Boite has no {method}.")));
    };
    Ok(serde_json::from_str(answer)?)
}
