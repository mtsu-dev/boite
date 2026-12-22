//! How Muse is started, and what it may do. Part of that is a flag of its process, and the rest is said on the wire.

use crate::{Launch, Session};
use api::threads::PermissionMode;

pub fn launch(session: &Session) -> Launch {
    let mut args = session.args.clone();
    args.extend(posture(session.permission_mode).1.iter().map(ToString::to_string));
    if session.private {
        args.push("--no-session-log".into());
    }
    // Its reminders are agents that each ask the model again at every step. Older releases refuse the setting.
    if release(&session.program) >= Some([1, 4, 13]) {
        args.extend(["-c", "run.reminder_roster={}"].map(String::from));
    }
    Launch { program: session.program.clone(), args, env: vec![] }
}

/// The model to ask for. `default` is Boite's word for the one of the person's own settings.
pub fn model(session: &Session) -> Option<&str> {
    session.model.as_deref().filter(|model| *model != "default")
}

/// What Muse does with what no rule of the person allows, and what it is started without.
pub fn posture(mode: PermissionMode) -> (&'static str, &'static [&'static str]) {
    match mode {
        PermissionMode::Default | PermissionMode::AcceptEdits => ("promptUnmatched", &[]),
        PermissionMode::Plan => ("denyUnmatched", &["--disable-write", "--disable-shell"]),
        PermissionMode::BypassPermissions | PermissionMode::Yolo | PermissionMode::DontAsk => {
            ("allowAll", &["--disable-sandbox"])
        }
    }
}

/// The release of a program, as its path has it: in its own name, or in that of its folder.
pub fn release(program: &str) -> Option<[u32; 3]> {
    let numbers = |word: &str| word.split('.').map(|number| number.parse().ok()).collect::<Option<Vec<u32>>>();
    let mut words = program.rsplit(['/', '\\']).take(2).flat_map(|part| part.split('-'));
    words.find_map(|word| numbers(word)?.try_into().ok())
}
