//! What dsh asks its model, as each source takes it.

use super::sources;
use crate::error::Result;
use agents::dsh::ROUTE;
use serde_json::{
    Map, Value, json,
    value::{RawValue, to_raw_value},
};
use std::collections::BTreeMap;

/// What a model reads. The rest could choose another route or another way to pay, or is of DeepSeek alone: Mistral and
/// Fireworks refuse a request with `thinking` or `store`.
const FIELDS: [&str; 14] = [
    "messages",
    "tools",
    "tool_choice",
    "tool_stream",
    "parallel_tool_calls",
    "stream",
    "stream_options",
    "max_tokens",
    "max_completion_tokens",
    "temperature",
    "top_p",
    "stop",
    "reasoning_effort",
    "response_format",
];

/// Each field as whoever asks wrote it, but for the model.
pub struct Asked(BTreeMap<String, Box<RawValue>>);

impl Asked {
    /// What a process asks. `None` for anything but a request to the one model it has.
    pub fn read(body: &[u8]) -> Option<Self> {
        let mut fields: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(body).ok()?;
        let model: String = serde_json::from_str(fields.get("model")?.get()).ok()?;
        let messages = fields.get_mut("messages")?;
        let mut said: Vec<Message> = serde_json::from_str(messages.get()).ok()?;
        if current_images(&mut said) {
            *messages = to_raw_value(&said).ok()?;
        }
        let thinking = fields.get("thinking").and_then(|told| serde_json::from_str::<Value>(told.get()).ok());
        if thinking.is_some_and(|told| told["type"] == "disabled") {
            fields.insert(EFFORT.into(), effort("off").ok()?);
        }
        fields.retain(|name, _| FIELDS.contains(&&**name));
        (model == ROUTE).then_some(Self(fields))
    }

    /// One question, to be answered in one piece. Without a level, each source has its own: not all have the same.
    pub fn once(content: &[Value], level: Option<&str>) -> Result<Self> {
        let messages = to_raw_value(&json!([{ "role": "user", "content": content }]))?;
        let mut fields = BTreeMap::from([("messages".into(), messages), ("stream".into(), to_raw_value(&false)?)]);
        if let Some(level) = level {
            fields.insert(EFFORT.into(), effort(level)?);
        }
        Ok(Self(fields))
    }

    pub fn streams(&self) -> bool {
        self.0.get("stream").is_some_and(|streams| streams.get() == "true")
    }

    /// The body that a source takes.
    pub fn to(&self, route: &str) -> Result<Vec<u8>> {
        let mut fields: BTreeMap<&str, &RawValue> = self.0.iter().map(|(name, value)| (&**name, &**value)).collect();
        let model = to_raw_value(route)?;
        fields.insert("model", &model);
        // It refuses what a model thought before its earlier answers.
        let answers = self.0.get("messages").filter(|_| sources::plan(route) == "mistral");
        let without = answers.map(|messages| {
            let mut said: Vec<Message> = serde_json::from_str(messages.get())?;
            said.iter_mut().for_each(|message| drop(message.remove("reasoning_content")));
            to_raw_value(&said)
        });
        let without = without.transpose()?;
        if let Some(messages) = &without {
            fields.insert("messages", messages);
        }
        Ok(serde_json::to_vec(&fields)?)
    }
}

const EFFORT: &str = "reasoning_effort";

/// All sources know a level by this field, and `none` as no thinking at all.
fn effort(level: &str) -> serde_json::Result<Box<RawValue>> {
    to_raw_value(if level == "off" { "none" } else { level })
}

type Message = Map<String, Value>;

/// OpenCode Go takes no image that the model already answered. Those it has not seen yet stay, all of them, and whether
/// any went is told.
fn current_images(messages: &mut [Message]) -> bool {
    let omitted = json!({ "type": "text",
        "text": "[Earlier image omitted. Use read_image to inspect the file again.]" });
    let is_answer = |message: &Message| message.get("role").is_some_and(|role| role == "assistant");
    let seen = messages.iter().rposition(is_answer).unwrap_or_default();
    let blocks = messages[..seen].iter_mut().filter_map(|message| message.get_mut("content")?.as_array_mut()).flatten();
    let mut images = blocks.filter(|block| block["type"] == "image_url").peekable();
    let changes = images.peek().is_some();
    images.for_each(|image| *image = omitted.clone());
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    const MISTRAL: &str = "mistral/deepseek-v4-1-flash-1017";

    fn to(asked: &Asked, route: &str) -> Value {
        serde_json::from_slice(&asked.to(route).unwrap()).unwrap()
    }

    fn read(asked: &Value) -> Option<Asked> {
        Asked::read(asked.to_string().as_bytes())
    }

    #[test]
    fn only_the_images_that_the_model_has_not_seen_go_with_a_request() {
        let image = |url: &str| json!({ "type": "image_url", "image_url": { "url": url } });
        let messages = json!([{ "role": "user", "content": [image("old")] }, { "role": "assistant", "content": "ok" },
            { "role": "tool", "tool_call_id": "1", "content": [image("left"), image("right")] }]);
        let asked = json!({ "model": ROUTE, "messages": messages, "stream": true, "provider": "other", "user": "u" });
        let asked = read(&asked).unwrap();
        assert!(asked.streams());
        let told = to(&asked, ROUTE);
        assert_eq!((told["provider"].is_null(), told["user"].is_null()), (true, true));
        assert_eq!(told["messages"][0]["content"][0]["type"], "text");
        assert_eq!(told["messages"][2], messages[2]);
        for other in [json!({ "model": "deepseek-official", "messages": [] }), json!({ "model": ROUTE }), json!([])] {
            assert!(read(&other).is_none(), "{other}");
        }
    }

    #[test]
    fn each_source_has_a_body_it_takes_whatever_the_agent_writes() {
        let said = json!({ "role": "user", "content": "a" });
        let answer = json!({ "role": "assistant", "content": "b", "reasoning_content": "why" });
        let asked = |more: Value| {
            let mut asked = json!({ "model": ROUTE, "stream": false, "messages": [said, answer], "store": false });
            asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            read(&asked).unwrap()
        };
        let thinks = asked(json!({ "thinking": { "type": "enabled" }, "reasoning_effort": "max" }));
        let bare = json!({ "role": "assistant", "content": "b" });
        let expected =
            json!({ "model": MISTRAL, "stream": false, "reasoning_effort": "max", "messages": [said, bare] });
        assert_eq!(to(&thinks, MISTRAL), expected);
        let still = asked(json!({ "thinking": { "type": "disabled" } }));
        let expected =
            json!({ "model": ROUTE, "stream": false, "reasoning_effort": "none", "messages": [said, answer] });
        assert_eq!(to(&still, ROUTE), expected);
    }

    #[test]
    fn a_question_names_a_level_only_if_it_has_one() {
        let level = |level: Option<&str>| {
            let asked = to(&Asked::once(&[json!({ "type": "text", "text": "a" })], level).unwrap(), MISTRAL);
            assert_eq!((&asked["model"], &asked["stream"]), (&json!(MISTRAL), &json!(false)));
            asked.get("reasoning_effort").cloned()
        };
        assert_eq!(
            [level(None), level(Some("low")), level(Some("off"))],
            [None, Some(json!("low")), Some(json!("none"))]
        );
    }
}
