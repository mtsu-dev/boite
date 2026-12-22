//! What Boite adds to the instructions of every agent. It names only commands that `boite help` lists.

use crate::{error::Result, settings::settings, store::Db, team};
use api::threads::Thread;

pub const INSTRUCTIONS: &str = "\
You run in Boite: Markdown chat on desktop and phone. `boite help` lists commands.
`boite where` shows cwd/project/branch. Stay in the checkout. Use a completion event. Avoid sleep loops. Delete scratch folders you created once done.
Panel: `boite show <file>[:line]`, `boite diff`, `boite browse <url>`. Copy external screenshots to a gitignored checkout folder. `boite attach <file>` (512 MB), then remove the copy. Paste its `![caption](file)` line alone. `boite proof <output-line> <unchecked> [capture]` shares the last command with that line.
`boite ask` delivers replies asynchronously. Keep working on independent tasks; silence grants no approval.
Need a key: `boite secret ask` opens a card and waits; `boite secret run`, `boite secret write` or `boite secret pipe` then uses it by its reference, in memory only. Keep secrets out of chat.
`boite task` tracks steps. `boite todo` tracks project work; claim asks the user to confirm completion.
`boite state` reads the UI state. `boite settings` reads the settings; `boite settings request` asks for a change on a card.
List projects with `boite projects`.
";

/// The rest of it, once the owner turned the incidents on.
pub const INCIDENTS: &str = "\
Incidents: this project keeps a private incident list. `boite report <title>` files one: a broken tool, a crash or a guard, even one you worked around. Keep working.
`!123` in a message names incident 123 of this project; `boite incidents` lists them and closes them. Never put a secret in one.
";

/// All of it, for the agent of a conversation.
pub fn instructions(db: &Db, thread: &Thread) -> Result<String> {
    let incidents = if settings(db)?.incidents { INCIDENTS } else { "" };
    Ok([INSTRUCTIONS, incidents, &team::guide(db, thread)?.unwrap_or_default()].concat())
}
