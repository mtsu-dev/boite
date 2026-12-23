//! What a client leaves on the core until somebody looks at it, and what it hears of a message while it is written.

use crate::is_false;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, SeqAccess, Unexpected, Visitor},
};
use serde_json::{Map, Value};
use std::fmt;

/// What the pages of a client leave out. The part says so in a field named `*Deferred`, and the client fetches it when
/// somebody opens the card. A part that is left out by none of these comes whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Light {
    /// Long outputs of calls that ended.
    #[serde(skip_serializing_if = "is_false")]
    pub compact_tools: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub compact_files: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub compact_images: bool,
    /// Long inputs of calls and what they made too.
    #[serde(skip_serializing_if = "is_false")]
    pub compact_tool_parts: bool,
    /// Long reasoning that is over: its first words and what it is about.
    #[serde(skip_serializing_if = "is_false")]
    pub compact_thinking: bool,
    /// All reasoning, which then says how long it is.
    #[serde(skip_serializing_if = "is_false")]
    pub omit_thinking: bool,
    /// Every call, or those that still run. The places of the other parts change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omit_tools: Option<Omit>,
    /// No text is cut, however heavy its message is.
    #[serde(skip_serializing_if = "is_false")]
    pub full_text: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Omit {
    All,
    Running,
}

impl Light {
    /// All that can be fetched later.
    pub const PAGE: Self = Self {
        compact_tools: true,
        compact_files: true,
        compact_images: true,
        compact_tool_parts: true,
        compact_thinking: true,
        omit_thinking: false,
        omit_tools: None,
        full_text: false,
    };
}

/// Among the fields of other parameters nobody tells which one is wrong, so these say it themselves.
impl<'de> Deserialize<'de> for Light {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let given = Map::<String, Value>::deserialize(from)?;
        let flag = |name: &str| match given.get(name) {
            None => Ok(false),
            Some(Value::Bool(on)) => Ok(*on),
            Some(_) => Err(D::Error::custom(format!("{name} must be a boolean"))),
        };
        let omit_tools = match given.get("omitTools") {
            None | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(Omit::All),
            Some(Value::String(which)) if which == "running" => Some(Omit::Running),
            Some(_) => return Err(D::Error::custom("omitTools must be a boolean or 'running'")),
        };
        Ok(Self {
            compact_tools: flag("compactTools")?,
            compact_files: flag("compactFiles")?,
            compact_images: flag("compactImages")?,
            compact_tool_parts: flag("compactToolParts")?,
            compact_thinking: flag("compactThinking")?,
            omit_thinking: flag("omitThinking")?,
            omit_tools,
            full_text: flag("fullText")?,
        })
    }
}

impl Serialize for Omit {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::All => to.serialize_bool(true),
            Self::Running => to.serialize_str("running"),
        }
    }
}

/// What a client can hear of a message while it is written. What it is once it is over reaches everybody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    /// Its text and its reasoning.
    Text,
    /// Its calls and their inputs.
    Tools,
    /// What a call that runs has written so far.
    LiveOutput,
}

impl Channel {
    pub const ALL: [Self; 3] = [Self::Text, Self::Tools, Self::LiveOutput];
}

impl<'de> Deserialize<'de> for Channel {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        match Value::deserialize(from)?.as_str() {
            Some("text") => Ok(Self::Text),
            Some("tools") => Ok(Self::Tools),
            Some("liveOutput") => Ok(Self::LiveOutput),
            _ => Err(D::Error::invalid_value(Unexpected::Other("something else"), &"one of text, tools, liveOutput")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Channels(pub Vec<Channel>);

impl<'de> Deserialize<'de> for Channels {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Names;
        impl<'de> Visitor<'de> for Names {
            type Value = Channels;

            fn expecting(&self, to: &mut fmt::Formatter) -> fmt::Result {
                to.write_str("an array of 'text', 'tools', 'liveOutput'")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut names: A) -> Result<Channels, A::Error> {
                let mut channels = vec![];
                while let Some(name) = names.next_element()? {
                    channels.push(name);
                }
                Ok(Channels(channels))
            }
        }
        from.deserialize_any(Names)
    }
}
