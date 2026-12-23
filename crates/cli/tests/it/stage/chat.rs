//! `POST /v1/chat/completions`, as OpenCode calls every API that has no dialect of its own.

use super::{Pieces, Say};
use serde_json::{Value, json};

pub fn answer(request: &Value, line: &[Say], pieces: &mut Pieces) {
    let chunk = |delta: Value, stop: Option<&str>, usage: Value| {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": stop });
        let chunk = json!({ "id": "chat", "object": "chat.completion.chunk", "created": 1, "model": request["model"],
            "choices": [choice], "usage": usage });
        format!("data: {chunk}\n\n")
    };
    let (mut calls, mut stop) = (0, "stop");
    for say in line {
        match say {
            Say::Think(text) => {
                text.split_inclusive(' ')
                    .for_each(|word| pieces.send(chunk(json!({ "reasoning_content": word }), None, Value::Null)));
            }
            Say::Text(text) => {
                text.split_inclusive(' ')
                    .for_each(|word| pieces.send(chunk(json!({ "content": word }), None, Value::Null)));
            }
            Say::Call(name, input) => {
                let id = api::random::<20>("");
                let function = json!({ "name": name, "arguments": input.to_string() });
                let call = json!({ "index": calls, "id": format!("call_{}", id.escape_ascii()), "type": "function",
                    "function": function });
                pieces.send(chunk(json!({ "tool_calls": [call] }), None, Value::Null));
                (calls, stop) = (calls + 1, "tool_calls");
            }
            Say::Wait(time) => pieces.wait(*time),
            Say::Hold => pieces.hold(),
            Say::Fail(..) => panic!("a refusal comes alone"),
        }
    }
    let usage = json!({ "prompt_tokens": 1200, "completion_tokens": 50, "total_tokens": 1250,
        "prompt_tokens_details": { "cached_tokens": 200 } });
    pieces.send(chunk(json!({}), Some(stop), usage));
    pieces.send("data: [DONE]\n\n".into());
}

pub fn refusal(status: u16, message: &str) -> Value {
    json!({ "error": { "message": message, "type": "error", "code": status } })
}
