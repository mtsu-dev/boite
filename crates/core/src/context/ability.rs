//! What each agent can leave out of what the person set up. The guides and the rules are words of Boite, which every
//! agent takes.

use crate::providers::Provider;
use agents::Protocol;

/// How much of a part an agent leaves out.
#[derive(Clone, Copy, PartialEq)]
pub enum Reach {
    All,
    /// This much stays.
    Some(&'static str),
    None,
}

pub enum Tools {
    /// It keeps any list of its own names. These are those of `light`: a name that a system lacks, as PowerShell on
    /// Linux, is ignored by the agent.
    Listed(&'static [&'static str]),
    /// It turns off those that it can do without, all at once.
    Optional,
    Fixed,
}

pub struct Ability {
    pub instructions: Reach,
    pub mcp: Reach,
    pub hooks: Reach,
    pub tools: Tools,
}

pub const LIGHT: &[&str] = &["Bash", "PowerShell", "Read", "Write", "Edit", "Glob", "Grep"];
const PI_LIGHT: &[&str] = &["bash", "powershell", "read", "write", "edit", "find", "grep"];
const DSH_LIGHT: &[&str] = &["bash", "pwsh", "read", "read_image", "write", "edit", "apply_patch", "glob", "grep"];

impl Ability {
    pub fn of(provider: &Provider) -> Self {
        let all = |tools| Self { instructions: Reach::All, mcp: Reach::All, hooks: Reach::All, tools };
        match provider.protocol {
            Some(Protocol::Claude | Protocol::Echo) => all(Tools::Listed(LIGHT)),
            Some(Protocol::Dsh) => all(Tools::Listed(DSH_LIGHT)),
            Some(Protocol::Pi) => {
                let is_extension =
                    |arg: &String| arg == "-e" || arg == "--extension" || arg.starts_with("--extension=");
                // It loads those even when it is told to load none.
                let has_own = provider.args.iter().any(is_extension);
                let hooks = if has_own { Reach::Some("the extensions its launch arguments name") } else { Reach::All };
                let instructions = Reach::Some("its SYSTEM.md");
                Self { instructions, hooks, ..all(Tools::Listed(PI_LIGHT)) }
            }
            Some(Protocol::Codex) => {
                Self { instructions: Reach::Some("the global AGENTS.md of its CODEX_HOME"), ..all(Tools::Optional) }
            }
            Some(Protocol::Acp | Protocol::Muse) | None => {
                Self { instructions: Reach::None, mcp: Reach::None, hooks: Reach::None, tools: Tools::Fixed }
            }
        }
    }
}

/// Whether a conversation of this agent can be left with nothing at all.
pub fn leaves_all(provider: &Provider) -> bool {
    matches!(provider.protocol, Some(Protocol::Claude | Protocol::Echo))
}
