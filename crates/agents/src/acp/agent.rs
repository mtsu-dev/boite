//! What only one agent does. Everything else in this folder holds for all of them.

use crate::{Event, Failure, Outcome, Prompt, Session};
use api::{
    messages::{Part, Trigger},
    threads::{PermissionMode, Phase},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Agent {
    /// It gives its failures as its answer, and asks its questions as permissions.
    Antigravity,
    /// Its permission mode is an argument.
    Grok,
    /// It says nothing when it does not know a conversation.
    Hermes,
    /// From its second version on: the first is like the others.
    OpenCode2,
    #[default]
    Other,
}

/// How the failures of Antigravity begin.
const FAILURES: [&str; 5] = [
    "Usage Limit Reached",
    "Agent connection was lost and could not be re-established:",
    "There was a network issue connecting to the server, please try again.",
    "the Antigravity account that signed this conversation is temporarily unavailable",
    "Agent execution error:",
];

impl Agent {
    /// By its program, for what comes before it introduces itself.
    pub fn of(program: &str) -> Self {
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let known = [("agy_acp_server", Self::Antigravity), ("grok", Self::Grok), ("hermes", Self::Hermes)];
        known.into_iter().find(|(start, _)| name.starts_with(start)).map_or(Self::Other, |(_, agent)| agent)
    }

    pub fn met(self, info: &Value) -> Self {
        let major = info["version"].as_str().and_then(|version| version.split('.').next()?.parse::<u32>().ok());
        if info["name"] == "OpenCode" && major >= Some(2) { Self::OpenCode2 } else { self }
    }

    pub fn args(self, session: &Session) -> Vec<String> {
        let grok = match session.permission_mode {
            PermissionMode::Default => "--permission-mode default agent",
            PermissionMode::AcceptEdits => "--permission-mode acceptEdits agent",
            PermissionMode::Plan => "--permission-mode plan agent",
            PermissionMode::BypassPermissions | PermissionMode::Yolo | PermissionMode::DontAsk => {
                "agent --always-approve"
            }
        };
        let arg = |arg: &String| match (self, arg.as_str()) {
            (Self::Grok, "agent") => grok.split(' ').map(Into::into).collect(),
            _ => vec![arg.clone()],
        };
        session.args.iter().flat_map(arg).collect()
    }

    /// Who Boite says it is. Antigravity offers Claude and GPT to Zed alone.
    pub fn client(self) -> &'static str {
        if self == Self::Antigravity { "zed" } else { "boite" }
    }

    /// What it is told with the folder. The subagents of Antigravity would outlive the turn, where nobody sees them.
    pub fn meta(self) -> Value {
        let off = json!({ "antigravity": { "disabledTools": ["run_workflow", "invoke_subagent"] } });
        if self == Self::Antigravity { off } else { json!({}) }
    }

    /// Whether what it says of a conversation it goes on with means that it has none.
    pub fn forgot(self, told: &Value) -> bool {
        self == Self::Hermes && told["modes"].is_null()
    }

    pub fn steer(self, Prompt { text, attachments, .. }: &Prompt) -> Option<(&'static str, Value)> {
        match self {
            _ if !attachments.is_empty() => None,
            Self::Grok => Some(("_x.ai/interject", json!({ "text": text }))),
            Self::OpenCode2 => Some(("_session/steering", json!({ "prompt": [{ "type": "text", "text": text }] }))),
            Self::Antigravity | Self::Hermes | Self::Other => None,
        }
    }

    /// What OpenCode 2 tells of its work beside the protocol.
    pub fn news(self, meta: &Value) -> Option<Event> {
        let compaction = &meta["opencode/compaction"];
        let progress = |phase, detail| Some(Event::Progress { phase, detail });
        match compaction["status"].as_str() {
            Some("started") => progress(Phase::Compacting, None),
            Some("completed") => {
                let trigger = if compaction["reason"] == "manual" { Trigger::Manual } else { Trigger::Auto };
                let part =
                    Part::Compaction { trigger, pre_tokens: None, post_tokens: None, summary: None, background: None };
                Some(Event::part(part))
            }
            _ => progress(Phase::Retrying, Some(meta["opencode/retry"]["error"]["message"].as_str()?.into())),
        }
    }

    pub fn is_question(self, call: &str) -> bool {
        self == Self::Antigravity && call.starts_with("interaction_")
    }

    /// The failure that a text is, if nothing follows it.
    pub fn failure(self, text: &str) -> Option<Outcome> {
        let text = text.trim();
        let limit = ["Usage Limit", "_EXHAUSTED", "Error 429"].iter().any(|sign| text.contains(sign));
        let why = if limit { Failure::Limit { resets_at: None } } else { Failure::Other };
        let fails = self == Self::Antigravity && FAILURES.iter().any(|start| text.starts_with(start));
        fails.then(|| Outcome::Failed { why, message: text.chars().take(1000).collect() })
    }

    /// The input of a call. The interface knows a command and its folder by one name each.
    pub fn input(self, given: &Value) -> Value {
        let mut input = given.clone();
        for (name, keys) in [("command", ["CommandLine", "command_line"]), ("cwd", ["Cwd", "WorkingDirectory"])] {
            if let (Self::Antigravity, Some(value)) = (self, keys.iter().find_map(|key| given.get(key))) {
                input[name] = value.clone();
            }
        }
        input
    }

    /// The text of what a call gave back, for the agents that do not leave it to the documents of the call.
    pub fn output(self, given: &Value) -> Option<String> {
        let at = ["", "/output", "/output_for_prompt", "/combinedOutput", "/FileContent/content", "/Content/content"];
        let text = at.iter().find_map(|at| given.pointer(at)?.as_str())?;
        Some(match (self, given["exitCode"].as_i64()) {
            (Self::Antigravity, Some(code)) => format!("{}\n[exit {code}]", text.trim()),
            _ => text.into(),
        })
    }
}
