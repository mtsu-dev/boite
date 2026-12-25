//! `POST /v1/responses`, as Codex and Muse call it. Codex reads less than this, and Muse asks again when a field is
//! missing.

use super::{Pieces, Say, tools};
use serde_json::{Value, json};

pub fn answer(request: &Value, line: &[Say], pieces: &mut Pieces) {
    let answer = opening(request);
    tell(pieces, "created", &json!({ "response": answer }));
    let mut output = vec![];
    for say in line {
        // What it is at first, what it has once it is whole, the part it has if any, and what its text is called.
        let (item, whole, part, kind, text) = match say {
            Say::Text(text) => {
                let item = json!({ "type": "message", "role": "assistant", "id": id("msg"), "content": [] });
                let part = |text| json!({ "type": "output_text", "text": text, "annotations": [] });
                (
                    item,
                    json!({ "content": [part(*text)] }),
                    Some(("content", part(""))),
                    "output_text",
                    text.to_string(),
                )
            }
            Say::Think(text) => {
                let item = json!({ "type": "reasoning", "id": id("rs"), "summary": [] });
                let part = |text| json!({ "type": "summary_text", "text": text });
                let whole = json!({ "summary": [part(*text)] });
                (item, whole, Some(("reasoning_summary", part(""))), "reasoning_summary_text", text.to_string())
            }
            Say::Call(name, input) => {
                // The tools of an MCP server are in a drawer of their own: `<drawer>/<tool>`.
                let named = name.split_once('/');
                let name = named.map_or(*name, |(_, name)| name);
                let drawer = named.map(|(drawer, _)| drawer);
                let drawer = drawer.or_else(|| tools(request).find(|(_, tool)| tool["name"] == name)?.0);
                let mut item = json!({ "type": "function_call", "id": id("fc"), "call_id": id("call"), "name": name,
                    "arguments": "" });
                if let Some(drawer) = drawer {
                    item["namespace"] = json!(drawer);
                }
                let input = input.to_string();
                (item, json!({ "arguments": input }), None, "function_call_arguments", input)
            }
            Say::Wait(time) => {
                pieces.wait(*time);
                continue;
            }
            Say::Hold => {
                pieces.hold();
                continue;
            }
            // Only the other dialect tells it.
            Say::Unpaid | Say::Fills(_) => continue,
            Say::Fail(..) => panic!("a refusal comes alone"),
        };
        let at = json!({ "item_id": item["id"], "output_index": output.len(), "content_index": 0, "summary_index": 0 });
        tell(
            pieces,
            "output_item.added",
            &with(&at, &json!({ "item": with(&item, &json!({ "status": "in_progress" })) })),
        );
        if let Some((kind, part)) = part {
            tell(pieces, &format!("{kind}_part.added"), &with(&at, &json!({ "part": part })));
        }
        for word in text.split_inclusive(' ') {
            tell(pieces, &format!("{kind}.delta"), &with(&at, &json!({ "delta": word })));
        }
        tell(pieces, &format!("{kind}.done"), &with(&at, &json!({ "text": text, "arguments": text })));
        let item = with(&with(&item, &whole), &json!({ "status": "completed" }));
        tell(pieces, "output_item.done", &with(&at, &json!({ "item": item })));
        output.push(item);
    }
    tell(pieces, "completed", &json!({ "response": whole(&answer, &json!(output)) }));
}

/// Muse has its model sum up a conversation: in words, with all its tools there, or as older ones do in a form, which is
/// every field of the one tool that it gives.
pub fn aside(request: &Value) -> Value {
    let grouped = tools(request).filter_map(|(drawer, tool)| Some((drawer?, tool))).collect::<Vec<_>>();
    let said = if let [(drawer, tool)] = grouped[..] {
        let fields = tool["parameters"]["properties"].as_object().into_iter().flatten();
        let filled: Value = fields.map(|(field, _)| (field.clone(), json!("aside"))).collect();
        json!({ "type": "function_call", "id": id("fc"), "call_id": id("call"), "name": tool["name"],
            "namespace": drawer, "arguments": filled.to_string(), "status": "completed" })
    } else {
        let part = json!({ "type": "output_text", "text": "aside", "annotations": [] });
        json!({ "type": "message", "role": "assistant", "id": id("msg"), "status": "completed", "content": [part] })
    };
    whole(&opening(request), &json!([said]))
}

fn opening(request: &Value) -> Value {
    json!({ "object": "response", "id": id("resp"), "created_at": 0, "model": request["model"],
        "status": "in_progress", "output": [], "error": null, "incomplete_details": null, "usage": null })
}

fn whole(answer: &Value, output: &Value) -> Value {
    let usage = json!({ "input_tokens": 1200, "input_tokens_details": { "cached_tokens": 200 }, "output_tokens": 50,
        "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": 1250 });
    with(answer, &json!({ "status": "completed", "output": output, "usage": usage }))
}

fn tell(pieces: &mut Pieces, kind: &str, more: &Value) {
    let event = json!({ "type": format!("response.{kind}"), "sequence_number": pieces.said.len() });
    pieces.event(&with(&event, more));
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
