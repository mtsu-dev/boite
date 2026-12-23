//! What was chosen for a conversation, in the words of the program.

use crate::Session;
use api::{context::ContextMode, threads::PermissionMode};

/// The efforts it has an option for.
const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Whether the program starts with a part of what the person set up.
pub fn keeps(session: &Session, part: fn(&ContextMode) -> bool) -> bool {
    !session.mochi && session.context.as_ref().is_none_or(part)
}

/// The model as the program knows it, without the provider in front.
pub fn name(model: &str) -> &str {
    model.strip_prefix("claude/").filter(|name| name.starts_with("claude-") && !name.contains('/')).unwrap_or(model)
}

pub fn level(session: &Session) -> Option<&str> {
    session.effort.as_deref().filter(|effort| LEVELS.contains(effort))
}

pub fn fast(session: &Session) -> bool {
    session.speed.as_deref() == Some("fast")
}

pub fn mode(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Default => "default",
        PermissionMode::AcceptEdits => "acceptEdits",
        PermissionMode::BypassPermissions | PermissionMode::Yolo => "bypassPermissions",
        PermissionMode::Plan => "plan",
        PermissionMode::DontAsk => "dontAsk",
    }
}
