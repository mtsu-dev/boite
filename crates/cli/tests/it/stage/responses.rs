//! `POST /v1/responses`, as Codex calls it.

use super::{Pieces, Say};
use serde_json::{Value, json};

pub fn answer(_: &Value, line: &[Say], pieces: &mut Pieces) {
    let answer = id("resp");
    pieces.event(&json!({ "type": "response.created", "response": { "id": answer } }));
    for say in line {
        let (item, whole, delta, text) = match say {
            Say::Text(text) => {
                let item = json!({ "type": "message", "role": "assistant", "id": id("msg"), "content": [] });
                let whole = json!({ "content": [{ "type": "output_text", "text": text }] });
                (item, whole, json!({ "type": "response.output_text.delta", "content_index": 0 }), *text)
            }
            Say::Think(text) => {
                let item = json!({ "type": "reasoning", "id": id("rs"), "summary": [] });
                let whole = json!({ "summary": [{ "type": "summary_text", "text": text }] });
                let delta = json!({ "type": "response.reasoning_summary_text.delta", "summary_index": 0 });
                (item, whole, delta, *text)
            }
            Say::Call(name, input) => {
                // The tools of an MCP server are in a drawer of their own: `<drawer>/<tool>`.
                let (drawer, name) = name.split_once('/').map_or((None, *name), |(drawer, name)| (Some(drawer), name));
                let item = json!({ "type": "function_call", "id": id("fc"), "call_id": id("call"), "name": name,
                    "namespace": drawer, "arguments": "" });
                (item, json!({ "arguments": input.to_string() }), Value::Null, "")
            }
            Say::Wait(time) => {
                pieces.wait(*time);
                continue;
            }
            Say::Fail(..) => panic!("a refusal comes alone"),
        };
        pieces.event(&json!({ "type": "response.output_item.added", "output_index": 0, "item": item }));
        for word in text.split_inclusive(' ') {
            let place = json!({ "item_id": item["id"], "output_index": 0, "delta": word });
            pieces.event(&with(&delta, &place));
        }
        let item = with(&item, &whole);
        pieces.event(&json!({ "type": "response.output_item.done", "output_index": 0, "item": item }));
    }
    let usage = json!({ "input_tokens": 1200, "input_tokens_details": { "cached_tokens": 200 }, "output_tokens": 50,
        "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": 1250 });
    pieces.event(&json!({ "type": "response.completed", "response": { "id": answer, "usage": usage } }));
}

/// An object with the fields of another on top.
fn with(object: &Value, more: &Value) -> Value {
    let fields = [object, more].into_iter().filter_map(Value::as_object).flatten();
    fields.map(|(key, value)| (key.clone(), value.clone())).collect()
}

fn id(prefix: &str) -> String {
    let id = api::random::<20>("");
    format!("{prefix}_{}", id.escape_ascii())
}

pub fn refusal(status: u16, message: &str) -> Value {
    let kind = if status == 429 { "rate_limit_exceeded" } else { "api_error" };
    json!({ "error": { "type": kind, "code": null, "message": message } })
}
