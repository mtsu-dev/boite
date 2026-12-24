//! `POST /v1/messages`, as Claude Code calls it.

use super::{Pieces, Say};
use serde_json::{Value, json};

/// A plan whose five hours are used up, until the year 2100.
pub const LIMIT: [(&str, &str); 3] = [
    ("anthropic-ratelimit-unified-status", "rejected"),
    ("anthropic-ratelimit-unified-reset", "4102444800"),
    ("anthropic-ratelimit-unified-representative-claim", "five_hour"),
];

/// Stands for the file the agent wants the plan in, which it names in its request.
const PLAN: &str = "{plan}";

pub fn answer(request: &Value, line: &[Say], pieces: &mut Pieces) {
    let full = line.iter().find_map(|say| if let Say::Fills(tokens) = say { Some(*tokens) } else { None });
    let message = message(request, &json!([]), None, full.unwrap_or(1000));
    pieces.event(&json!({ "type": "message_start", "message": message }));
    let (mut index, mut stop) = (0, "end_turn");
    for say in line {
        let (block, deltas) = match say {
            Say::Text(text) => (json!({ "type": "text", "text": "" }), words(text, "text_delta", "text")),
            Say::Think(text) => {
                let mut deltas = words(text, "thinking_delta", "thinking");
                deltas.push(json!({ "type": "signature_delta", "signature": "signed" }));
                (json!({ "type": "thinking", "thinking": "", "signature": "" }), deltas)
            }
            Say::Call(name, input) => {
                stop = "tool_use";
                let block = json!({ "type": "tool_use", "id": id("toolu"), "name": name, "input": {} });
                let mut input = input.to_string();
                if input.contains(PLAN) {
                    input = input.replace(PLAN, &plan(&request.to_string()));
                }
                (block, words(&input, "input_json_delta", "partial_json"))
            }
            Say::Wait(time) => {
                pieces.wait(*time);
                continue;
            }
            Say::Hold => {
                pieces.hold();
                continue;
            }
            // The one was told as it began, and only the other dialect tells the other.
            Say::Fills(_) | Say::Unpaid => continue,
            Say::Fail(..) => panic!("a refusal comes alone"),
        };
        pieces.event(&json!({ "type": "content_block_start", "index": index, "content_block": block }));
        for delta in deltas {
            pieces.event(&json!({ "type": "content_block_delta", "index": index, "delta": delta }));
        }
        pieces.event(&json!({ "type": "content_block_stop", "index": index }));
        index += 1;
    }
    let end = json!({ "stop_reason": stop, "stop_sequence": null });
    pieces.event(&json!({ "type": "message_delta", "delta": end, "usage": { "output_tokens": 50 } }));
    pieces.event(&json!({ "type": "message_stop" }));
}

fn message(request: &Value, content: &Value, stop: Option<&str>, full: u32) -> Value {
    let usage = json!({ "input_tokens": full, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 200,
        "output_tokens": 1 });
    json!({ "id": id("msg"), "type": "message", "role": "assistant", "model": request["model"], "content": content,
        "stop_reason": stop, "stop_sequence": null, "usage": usage })
}

/// What it asks before it takes another model: whether that one answers.
pub fn aside(request: &Value) -> Value {
    message(request, &json!([{ "type": "text", "text": "aside" }]), Some("end_turn"), 1000)
}

/// The path around `/plans/` in a request, as JSON has it. There, Windows has two `\` for each `/`.
fn plan(request: &str) -> String {
    let folder = ["/plans/", r"\\plans\\"].into_iter().find(|folder| request.contains(folder));
    let folder = folder.expect("a plan is asked for in plan mode");
    let (before, after) = request.split_once(folder).unwrap();
    let start = before.rfind([' ', '"', '`']).map_or(0, |at| at + 1);
    let (name, _) = after.split_once(".md").expect("a plan is a Markdown file");
    format!("{}{folder}{name}.md", &before[start..])
}

fn id(prefix: &str) -> String {
    let id = api::random::<20>("");
    format!("{prefix}_{}", id.escape_ascii())
}

fn words(text: &str, kind: &str, field: &str) -> Vec<Value> {
    text.split_inclusive(' ').map(|word| json!({ "type": kind, field: word })).collect()
}

pub fn refusal(status: u16, message: &str) -> Value {
    let kind = match status {
        401 => "authentication_error",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    };
    json!({ "type": "error", "error": { "type": kind, "message": message } })
}
