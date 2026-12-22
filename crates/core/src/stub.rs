//! Methods this core does not have yet, with the answer that lets a client do without them.
//!
//! A line leaves when its domain arrives. A method that is not here either is unknown, which a client takes as it
//! takes an older core.

use crate::error::{Error, Result, log};
use serde_json::value::RawValue;

const ANSWERS: &[(&str, &str)] = &[
    ("core.desktopUpdateStatus", "null"),
    (
        "core.updateStatus",
        concat!(
            r#"{"mode":"manual","phase":"idle","currentVersion":""#,
            env!("CARGO_PKG_VERSION"),
            r#"","version":null,"channel":"stable","publishedAt":null,"checkedAt":null,"received":0,"total":null,"error":null,
                "choosesChannel":false,"movedToRelease":null,"pendingMove":null,"blocked":null}"#
        ),
    ),
    ("drafts.media", "{}"),
    ("devices.sessions", r#"{"sessions":[],"control":{}}"#),
    ("group.get", "null"),
    ("plugins.list", "[]"),
    ("plugins.ui", "[]"),
    ("presence.set", r#"{"active":false,"targets":[]}"#),
    ("sharedProjects.list", "[]"),
    // It has nowhere to send anything to, and says so.
    ("telemetry.configure", TELEMETRY),
    ("telemetry.state", TELEMETRY),
    ("workflows.templates.list", "[]"),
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
