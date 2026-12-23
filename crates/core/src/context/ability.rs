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
    /// It keeps any list of these names. It has no other one.
    Named(&'static Names),
    /// It turns off those that it can do without, all at once.
    Optional,
    Fixed,
}

/// The tools of an agent that says which it has.
pub struct Names {
    pub all: &'static [&'static str],
    pub light: &'static [&'static str],
    /// It allows or denies them together.
    pub together: &'static [&'static str],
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
/// OpenCode asks the one permission to edit for `write` and `apply_patch` too.
const OPENCODE: Names = Names {
    all: &[
        "bash",
        "read",
        "edit",
        "write",
        "apply_patch",
        "glob",
        "grep",
        "list",
        "task",
        "webfetch",
        "websearch",
        "codesearch",
        "todowrite",
        "todoread",
        "skill",
        "lsp",
        "question",
    ],
    light: &["bash", "read", "edit", "write", "apply_patch", "glob", "grep"],
    together: &["edit", "write", "apply_patch"],
};
/// Without the two that Boite always turns off.
const ANTIGRAVITY: Names = Names {
    all: &[
        "list_directory",
        "search_directory",
        "find_file",
        "view_file",
        "create_file",
        "edit_file",
        "run_command",
        "ask_question",
        "generate_image",
        "search_web",
        "read_url_content",
        "schedule",
        "finish",
    ],
    light: &["run_command", "view_file", "create_file", "edit_file", "find_file", "search_directory", "list_directory"],
    together: &[],
};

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
            Some(Protocol::Acp) => Self::acp(&provider.id, &provider.quirks),
            Some(Protocol::Muse) | None => Self::fixed(),
        }
    }

    /// Each agent of this protocol can do more or less.
    pub fn acp(id: &str, quirks: &[String]) -> Self {
        match id {
            "opencode" => Self::opencode(Tools::Named(&OPENCODE)),
            // The second one denies a tool when it is called, and still tells the model of it.
            "opencode-v2" => Self::opencode(Tools::Fixed),
            // The rules and the hooks of a folder always load.
            _ if quirks.iter().any(|quirk| quirk == "antigravity") => Self {
                mcp: Reach::Some("the servers of its mcp_config.json"),
                tools: Tools::Named(&ANTIGRAVITY),
                ..Self::fixed()
            },
            _ => Self::fixed(),
        }
    }

    fn fixed() -> Self {
        Self { instructions: Reach::None, mcp: Reach::None, hooks: Reach::None, tools: Tools::Fixed }
    }

    /// Without the files of a project, it would go without its servers and its plugins too.
    fn opencode(tools: Tools) -> Self {
        let instructions = Reach::Some("its AGENTS.md files and the instructions its config names");
        Self { instructions, mcp: Reach::All, hooks: Reach::All, tools }
    }
}

/// Whether a conversation of this agent can be left with nothing at all.
pub fn leaves_all(provider: &Provider) -> bool {
    matches!(provider.protocol, Some(Protocol::Claude | Protocol::Echo))
}
