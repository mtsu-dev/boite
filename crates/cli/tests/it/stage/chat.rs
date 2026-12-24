//! `POST /v1/chat/completions`, as OpenCode calls every API that has no dialect of its own, and as Douane answers it: a
//! subscription paid.

use super::{Pieces, Say};
use serde_json::{Value, json};

pub fn answer(request: &Value, line: &[Say], pieces: &mut Pieces) {
    let chunk = |delta: Value, stop: Option<&str>, usage: Value| {
        let choice = json!({ "index": 0, "delta": delta, "finish_reason": stop });
        let chunk = json!({ "id": "chat", "object": "chat.completion.chunk", "created": 1, "model": request["model"],
            "choices": [choice], "usage": usage });
        format!("data: {chunk}\n\n")
    };
    let (mut calls, mut stop, mut payer, mut size) = (0, "stop", "go", 1200);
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
            Say::Unpaid => payer = "zen",
            Say::Fills(tokens) => size = *tokens,
            Say::Fail(..) => panic!("a refusal comes alone"),
        }
    }
    let usage = json!({ "prompt_tokens": size, "completion_tokens": 50, "total_tokens": size + 50,
        "prompt_tokens_details": { "cached_tokens": 200 }, "opencode": { "billing_source": payer } });
    pieces.send(chunk(json!({}), Some(stop), usage));
    pieces.send("data: [DONE]\n\n".into());
}

pub fn aside(_: &Value) -> Value {
    let choice = json!({ "index": 0, "message": { "role": "assistant", "content": "aside" }, "finish_reason": "stop" });
    json!({ "id": "chat", "object": "chat.completion", "choices": [choice],
        "usage": { "prompt_tokens": 10, "completion_tokens": 1, "opencode": { "billing_source": "go" } } })
}

pub fn refusal(status: u16, message: &str) -> Value {
    json!({ "error": { "message": message, "type": "error", "code": status } })
}
