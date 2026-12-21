//! `POST /v1/messages`, as Claude Code calls it.

use super::{Pieces, Say};
use serde_json::{Value, json};

pub fn answer(request: &Value, line: &[Say], pieces: &mut Pieces) {
    let usage = json!({ "input_tokens": 1000, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 200,
        "output_tokens": 1 });
    let message = json!({ "id": id("msg"), "type": "message", "role": "assistant", "model": request["model"],
        "content": [], "stop_reason": null, "stop_sequence": null, "usage": usage });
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
                (block, words(&input.to_string(), "input_json_delta", "partial_json"))
            }
            Say::Wait(time) => {
                pieces.wait(*time);
                continue;
            }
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
