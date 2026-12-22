//! Methods this core does not have yet, with the answer that lets a client do without them.
//!
//! A line leaves when its domain arrives. A method that is not here either is unknown, which a client takes as it
//! takes an older core.

use crate::error::{Error, Result, log};
use serde_json::value::RawValue;

const ANSWERS: &[(&str, &str)] = &[
    ("accounts.logins", "[]"),
    (
        "agents.snapshot",
        r#"{"revision":0,"profiles":[],"sessions":[],"routines":[],"triggers":[],"mailboxes":[],"remoteAccesses":[],"status":[],
            "watches":[],"accountGrants":[],"limits":{"paused":false},"entrusted":[],"brainRoot":{"path":"","custom":false}}"#,
    ),
    ("announcements.list", r#"{"items":[],"fetchedAt":null,"error":null,"blocked":null}"#),
    ("browser.remoteStatus", r#"{"live":false,"tabs":[],"available":false}"#),
    ("client.preferences", r#"{"ok":true,"desktop":null,"desktopChosen":null}"#),
    (
        "collaboration.get",
        r#"{"self":{"coreId":"","threadId":""},"config":{"mode":"brief","resources":"","remote":false,"paused":false},
            "autoPaused":false,"messages":[],"sent":0,"sendLimit":null,"wakes":0,"wakeLimit":null,"requests":[]}"#,
    ),
    ("composer.listPage", r#"{"records":[]}"#),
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
    (
        "delegation.get",
        r#"{"rootThreadId":"","settlement":"settled","config":{"enabled":false,"paused":false,"profiles":[],"anyModel":true},
            "defaultRoute":null,"defaultApplies":false,"agents":[],"nativeAgents":[],"messages":[],"turnsUsed":0,
            "usage":{"inputTokens":0,"outputTokens":0,"cacheReadTokens":0,"cacheWriteTokens":0,"costUsdEquivalent":null}}"#,
    ),
    ("devices.sessions", r#"{"sessions":[],"control":{}}"#),
    ("files.locate", "[]"),
    ("group.get", "null"),
    ("keybindings.get", r#"{"path":"","bindings":{},"errors":[]}"#),
    ("plugins.list", "[]"),
    ("plugins.ui", "[]"),
    (
        "policy.get",
        r#"{"file":"","present":false,"values":{},"locked":[],"problems":[],"failedClosed":false,"readAt":0}"#,
    ),
    ("projects.categories", "[]"),
    ("providers.updates", "[]"),
    ("quotas.list", "[]"),
    (
        "resources.memoryStatus",
        r#"{"state":"ok","agentBytes":0,"availableBytes":0,"limits":{"budgetMb":0,"threadMemoryCapMb":0,"memoryReserveMb":0}}"#,
    ),
    ("secrets.held", r#"{"held":[]}"#),
    ("secrets.pending", "[]"),
    ("sharedProjects.list", "[]"),
    ("threads.focus", r#"{"ok":true}"#),
    ("threads.pullRequest", "null"),
    ("workflows.list", "[]"),
    ("workflows.templates.list", "[]"),
];

/// What a client expects of a conversation's row and this core does not keep yet.
pub const THREAD: &str = concat!(
    r#"{"incognitoParent":false"#,
    r#","branchNamingPending":false"#,
    r#","promptCache":null"#,
    r#","worktreeRemoved":null"#,
    r#","folderGone":null"#,
    r#","requestSince":null"#,
    r#","waited":null"#,
    r#","backgroundWork":null"#,
    r#","backgroundWait":null"#,
    r#","agentDoneAt":null"#,
    r#","pendingMove":null"#,
    r#","machineMove":null"#,
    r#","moveNote":null"#,
    r#","pendingAnswers":[]"#,
    r#","subagentQuestions":[]"#,
    r#","retry":null"#,
    r#","recovery":null"#,
    r#","activityControls":null"#,
    r#","pullRequestWatches":[]"#,
    r#","wake":null"#,
    r#","snoozedUntil":null"#,
    "}"
);

/// The same, of one that it opens.
pub const SNAPSHOT: &str = concat!(
    r#"{"memoryEvents":[]"#,
    r#","background":[]"#,
    r#","suggestion":null"#,
    r#","backgroundHistory":[]"#,
    r#","activity":{"goal":null,"loop":null,"tasks":[]}"#,
    r#","messageOffset":0"#,
    r#","contactHold":null"#,
    r#","contactToolsHeld":false"#,
    "}"
);

pub fn answer(method: &str) -> Result<&'static RawValue> {
    let Some((_, answer)) = ANSWERS.iter().find(|(name, _)| *name == method) else {
        log!("missing: {method}");
        return Err(Error::Unknown(format!("This version of Boite has no {method}.")));
    };
    Ok(serde_json::from_str(answer)?)
}
