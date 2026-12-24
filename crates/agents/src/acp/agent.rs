//! What only one agent does. Everything else in this folder holds for all of them.

use super::antigravity::{self, payload};
use crate::{
    Background, Event, Prompt, Session,
    read::{text, words},
};
use api::{
    messages::{Part, Trigger},
    threads::{BackgroundKind, PermissionMode, Phase},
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

impl Agent {
    /// As the file of its provider says, or by its program.
    pub fn of(session: &Session) -> Self {
        let quirk = |quirk: &str| session.quirks.iter().any(|it| it == quirk);
        let name = session.program.rsplit(['/', '\\']).next().unwrap_or(&session.program);
        let known = [
            ("antigravity", "agy_acp_server", Self::Antigravity),
            ("grok", "grok", Self::Grok),
            ("hermes", "hermes", Self::Hermes),
        ];
        let found = known.into_iter().find(|(named, start, _)| quirk(named) || name.starts_with(start));
        found.map_or(Self::Other, |(.., agent)| agent)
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
            // One that is only asked what it offers has no mode.
            (Self::Grok, "agent") if !session.look => grok.split(' ').map(Into::into).collect(),
            _ => vec![arg.clone()],
        };
        session.args.iter().flat_map(arg).collect()
    }

    /// Who Boite says it is. Antigravity offers Claude and GPT to Zed alone.
    pub fn client(self) -> Value {
        match self {
            Self::Antigravity => json!({ "name": "zed", "version": "0.0.0" }),
            Self::Grok | Self::Hermes | Self::OpenCode2 | Self::Other => {
                json!({ "name": "boite", "version": env!("CARGO_PKG_VERSION") })
            }
        }
    }

    /// Whether it takes words in the middle of a prompt.
    pub fn steers(self) -> bool {
        matches!(self, Self::Grok | Self::OpenCode2)
    }

    pub fn steer(self, prompt: &Prompt) -> Option<(&'static str, Value)> {
        match self {
            Self::OpenCode2 => Some(("_session/steering", json!({ "prompt": blocks(prompt) }))),
            _ if !prompt.attachments.is_empty() => None,
            Self::Grok => Some(("_x.ai/interject", json!({ "text": prompt.text }))),
            Self::Antigravity | Self::Hermes | Self::Other => None,
        }
    }

    /// What OpenCode 2 tells of its work beside the protocol.
    pub fn news(self, meta: &Value) -> Option<Event> {
        if let Some(all) = meta["opencode/background"].as_array() {
            return Some(Event::Background(all.iter().map(background).collect()));
        }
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

    /// Whether a call starts agents that work on after the prompt.
    pub fn launches(self, told: &Value) -> bool {
        match self {
            Self::Antigravity => antigravity::launches(told),
            Self::Hermes => words(&told["title"]).split(':').next() == Some("delegate_task"),
            Self::Grok | Self::OpenCode2 | Self::Other => false,
        }
    }

    pub fn input(self, given: &Value, output: &Value) -> Value {
        if self == Self::Antigravity { payload::input(given, output) } else { given.clone() }
    }

    /// The text of what a call gave back. Most say it in the documents of the call instead.
    pub fn output(self, given: &Value) -> String {
        if self == Self::Antigravity {
            return payload::output(given);
        }
        let text = |at: &[&str]| at.iter().find_map(|at| Some(given.pointer(at)?.as_str()?.into()));
        // Grok gives the bytes of a text, and beside them what its model reads, which begins with the exit code.
        let byte = |byte: &Value| u8::try_from(byte.as_u64()?).ok();
        let bytes = || given["output"].as_array()?.iter().map(byte).collect::<Option<Vec<u8>>>();
        let bytes = || bytes().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let others = ["/output_for_prompt", "/combinedOutput", "/FileContent/content", "/Content/content"];
        text(&["", "/output"]).or_else(bytes).or_else(|| text(&others)).unwrap_or_else(|| given.to_string())
    }
}

/// Something that the [bridge](crate::opencode) of OpenCode 2 left running.
fn background(told: &Value) -> Background {
    let kind = match words(&told["kind"]) {
        "shell" => BackgroundKind::Shell,
        "agent" => BackgroundKind::Agent,
        _ => BackgroundKind::Other,
    };
    Background { id: text(&told["id"]), kind, description: text(&told["description"]), tool_id: None }
}

/// A prompt as the protocol has it.
pub fn blocks(prompt: &Prompt) -> Vec<Value> {
    let (text, images) = prompt.clone().split();
    let image = |(mime_type, data)| json!({ "type": "image", "mimeType": mime_type, "data": data });
    [json!({ "type": "text", "text": text })].into_iter().chain(images.into_iter().map(image)).collect()
}
