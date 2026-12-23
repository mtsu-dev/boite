//! How a prompt goes on and ends.

use super::*;

const PROMPT: &str = "/api/session/ses_1/prompt";
const INTERRUPT: &str = "/api/session/ses_1/interrupt";

fn step(input: u64) -> Value {
    json!({ "tokens": { "input": input, "output": 3, "reasoning": 2, "cache": { "read": 5, "write": 1 } } })
}

#[test]
fn a_prompt_ends_with_what_it_used_and_cost() {
    let mut scene = Scene::open();
    let image = json!({ "type": "image", "mimeType": "image/png", "data": "YQ==" });
    let prompt = json!({ "prompt": [{ "type": "text", "text": "look" }, image] });
    let number = scene.asks("session/prompt", prompt);
    // The server may speak before it answers.
    scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
    scene.event("session.text.delta", json!({ "delta": "I look." }));
    assert!(scene.texts().is_empty());
    let body = scene.told(PROMPT, json!({ "id": "msg_1" })).unwrap();
    assert_eq!(
        body,
        json!({ "text": "look", "files": [{ "uri": "data:image/png;base64,YQ==" }], "delivery": "steer" })
    );
    assert_eq!(scene.texts(), ["I look."]);
    scene.event("session.step.ended", step(10));
    let used = scene.said().remove(0);
    assert_eq!((&used["used"], &used["size"]), (&json!(21), &json!(1000)));
    scene.event("session.step.ended", step(20));
    scene.event("session.execution.succeeded", json!({}));
    scene.told(OWN, json!({ "cost": 1.5 }));
    let result = &scene.answer(number)["result"];
    let usage = json!({ "inputTokens": 30, "outputTokens": 6, "thoughtTokens": 4, "cachedReadTokens": 10,
        "cachedWriteTokens": 2, "totalTokens": 52, "cost": 0.5 });
    assert_eq!(*result, json!({ "stopReason": "end_turn", "usage": usage }));
}

/// What nobody can say it cost is not put on the next prompt.
#[test]
fn a_cost_that_cannot_be_read_is_nobodys() {
    let mut scene = Scene::open();
    let ends = |scene: &mut Scene, before: Option<Value>, after: Option<Value>| {
        let number = scene.prompts("go");
        if let Some(cost) = before {
            scene.told(OWN, json!({ "cost": cost }));
        }
        scene.told(PROMPT, json!({ "id": "msg_1" }));
        scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
        scene.event("session.execution.succeeded", json!({}));
        match after {
            Some(cost) => _ = scene.told(OWN, json!({ "cost": cost })),
            None => scene.fails(OWN),
        }
        scene.answer(number)["result"]["usage"]["cost"].clone()
    };
    assert_eq!(ends(&mut scene, None, None), Value::Null);
    assert_eq!(ends(&mut scene, Some(json!(3.0)), Some(json!(3.25))), 0.25);
    assert_eq!(ends(&mut scene, None, None), Value::Null);
    assert_eq!(ends(&mut scene, Some(Value::Null), Some(json!(5.0))), Value::Null, "nor is what was there before it");
    assert_eq!(ends(&mut scene, None, Some(json!(5.5))), 0.5);
}

/// An end that comes while added words wait for the model is not theirs.
#[test]
fn a_prompt_goes_on_for_the_words_added_to_it() {
    for is_delivered in [true, false] {
        let mut scene = Scene::open();
        let number = scene.prompts("go");
        scene.told(PROMPT, json!({ "id": "msg_1" }));
        scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
        let first = scene.steers("more");
        let second = scene.steers("and more");
        scene.event("session.execution.succeeded", json!({}));
        if !is_delivered {
            scene.event("session.inbox.cancelled", json!({ "inboxID": "msg_2" }));
        }
        scene.told(PROMPT, json!({ "id": "msg_2" }));
        let mut said = scene.said();
        if is_delivered {
            // One at a time: the second goes once the first is there.
            scene.told(PROMPT, json!({ "id": "msg_3" }));
            assert_eq!(scene.answer(second)["result"]["outcome"], "steered");
            scene.event("session.execution.started", json!({}));
            scene.event("session.inbox.delivered", json!({ "inboxID": "msg_2" }));
            scene.event("session.inbox.delivered", json!({ "inboxID": "msg_3" }));
            scene.event("session.text.delta", json!({ "delta": "both" }));
            assert_eq!(scene.texts(), ["both"]);
            scene.event("session.execution.succeeded", json!({}));
        }
        scene.told(OWN, json!({ "cost": 1.0 }));
        said.extend(scene.said());
        let answered = |number: u64| said.iter().find(|said| said["id"] == number).map(|said| said["result"].clone());
        assert_eq!(answered(first).unwrap()["outcome"], "steered");
        assert_eq!(answered(number).unwrap()["stopReason"], "end_turn");
        if !is_delivered {
            assert_eq!(answered(second).unwrap()["outcome"], "promptRequired", "it is for the next one");
        }
    }
    let mut scene = Scene::open();
    let number = scene.steers("nobody runs");
    assert_eq!(scene.answer(number)["result"]["outcome"], "promptRequired");
}

#[test]
fn a_stop_ends_a_prompt_wherever_it_is() {
    // Before the server has the words: it is told again, for it may have heard it of nothing.
    let mut scene = Scene::open();
    let number = scene.prompts("go");
    scene.stops();
    scene.stops();
    scene.told(INTERRUPT, json!({}));
    scene.event("session.execution.interrupted", json!({}));
    scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
    scene.told(PROMPT, json!({ "id": "msg_1" }));
    scene.told(INTERRUPT, json!({}));
    scene.event("session.text.delta", json!({ "delta": "late" }));
    scene.event("session.execution.interrupted", json!({}));
    scene.told(OWN, json!({ "cost": 1.0 }));
    let said = scene.said();
    assert_eq!((said.len(), &said[0]["result"]["stopReason"]), (1, &json!("cancelled")), "{number}");

    // While words are added that the server never answers for, with what was used so far.
    let number = scene.prompts("go");
    scene.told(PROMPT, json!({ "id": "msg_2" }));
    let steer = scene.steers("more");
    scene.event("session.step.ended", step(10));
    scene.stops();
    scene.event("session.execution.interrupted", json!({}));
    scene.fails(OWN);
    let said = scene.said();
    let answered = |number: u64| said.iter().find(|said| said["id"] == number).unwrap()["result"].clone();
    assert_eq!(answered(steer)["outcome"], "promptRequired");
    let ended = answered(number);
    assert_eq!((&ended["stopReason"], &ended["usage"]["inputTokens"]), (&json!("cancelled"), &json!(10)));
    scene.told(PROMPT, json!({ "id": "msg_3" }));
    assert!(scene.said().is_empty(), "that answer comes too late for anything");

    // While it waits for what the conversation cost: no word reaches the server.
    let number = scene.prompts("go");
    scene.stops();
    assert_eq!(scene.answer(number)["result"]["stopReason"], "cancelled");
    scene.told(OWN, json!({ "cost": 1.0 }));
    assert!(!scene.todo.iter().any(|it| matches!(it, Do::Call(call) if call.path == PROMPT)), "{:?}", scene.todo);
}

#[test]
fn a_spent_quota_ends_the_prompt_and_a_passing_limit_does_not() {
    let mut scene = Scene::open();
    let number = scene.prompts("go");
    scene.told(PROMPT, json!({ "id": "msg_1" }));
    let retry = |message: &str| json!({ "error": { "message": message, "status": 429, "retryAfterMs": 5000 } });
    scene.event("session.retry.scheduled", retry("Too many requests"));
    assert_eq!(scene.said()[0]["_meta"]["opencode/retry"]["error"]["message"], "Too many requests");
    let spent = "OpenCode Go usage limit reached (weekly, resets in 2d 18h).";
    scene.event("session.retry.scheduled", retry(spent));
    scene.told(OWN, json!({ "cost": 1.0 }));
    assert!(scene.said().is_empty(), "it is over once the server does not ask again");
    scene.told(INTERRUPT, json!({}));
    let error = &scene.answer(number)["error"];
    assert_eq!((&error["message"], &error["data"]["limit"]), (&json!(spent), &json!({ "resetsIn": 237_600_000 })));

    let number = scene.prompts("go");
    scene.told(PROMPT, json!({ "id": "msg_2" }));
    scene.event("session.inbox.delivered", json!({ "inboxID": "msg_2" }));
    scene.event("session.execution.failed", json!({ "error": { "message": "it broke", "status": 500 } }));
    scene.told(OWN, json!({ "cost": 1.0 }));
    let error = &scene.answer(number)["error"];
    assert_eq!((&error["message"], &error["data"]["limit"]), (&json!("it broke"), &Value::Null));
}

#[test]
fn a_summary_empties_the_window_in_a_prompt_and_between_two() {
    let mut scene = Scene::open();
    scene.asks("session/prompt", json!({ "prompt": [{ "type": "text", "text": "/compact" }] }));
    scene.told("/api/session/ses_1/compact", json!({ "id": "msg_1" }));
    scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
    scene.event("session.compaction.started", json!({}));
    scene.event("session.compaction.ended", json!({}));
    scene.told(OWN, json!({ "cost": 1.0 }));
    let said = scene.said();
    let status = |at: usize| (words(&said[at]["compactionId"]), words(&said[at]["status"]));
    assert_eq!((status(0), status(1)), (("opencode-1", "in_progress"), ("opencode-1", "completed")));
    assert_eq!(said[2]["result"]["stopReason"], "end_turn");

    scene.event("session.compaction.started", json!({}));
    scene.event("session.compaction.ended", json!({}));
    scene.event("session.step.ended", step(10));
    let said = scene.said();
    assert_eq!((words(&said[0]["compactionId"]), &said[1]["used"]), ("opencode-2", &json!(21)));

    let number = scene.asks("session/prompt", json!({ "prompt": [{ "type": "text", "text": "/compact" }] }));
    scene.told("/api/session/ses_1/compact", json!({ "id": "msg_2" }));
    scene.event("session.inbox.delivered", json!({ "inboxID": "msg_2" }));
    scene.event("session.compaction.failed", json!({ "error": { "message": "too long" } }));
    scene.told(OWN, json!({ "cost": 1.0 }));
    assert_eq!(scene.answer(number)["error"]["message"], "too long");
}

#[test]
fn a_command_of_opencode_is_run_as_one() {
    let mut scene = Scene::open();
    let number = scene.prompts("/review the  parser");
    let Call { to, body, .. } = scene.call("/api/session/ses_1/command");
    let body = body.unwrap();
    assert_eq!((&body["name"], &body["text"]), (&json!("review"), &json!("the  parser")));
    // It has no name there.
    scene.does(|bridge, steps| bridge.told(to, Ok(Value::Null), steps));
    scene.event("session.execution.succeeded", json!({}));
    scene.told(OWN, json!({ "cost": 1.0 }));
    assert_eq!(scene.answer(number)["result"]["stopReason"], "end_turn");
    scene.prompts("/unknown thing");
    assert_eq!(scene.told(PROMPT, json!({ "id": "msg_1" })).unwrap()["text"], "/unknown thing");
}

fn job(id: &str, kind: &str, label: &str, child: Option<&str>, status: &str) -> Value {
    json!({ "info": { "id": id, "sessionID": "ses_1", "kind": kind, "description": label, "childSessionID": child,
        "status": status } })
}

/// What runs on after a prompt that ended well does so beside the conversation. A prompt that was stopped leaves nothing.
#[test]
fn what_opencode_leaves_running_is_told() {
    let mut scene = Scene::open();
    let labels = |scene: &mut Scene| {
        let said = scene.said();
        let last = said.iter().rev().find_map(|said| said["_meta"]["opencode/background"].as_array().cloned());
        last.map(|all| all.iter().map(|job| text(&job["description"])).collect::<Vec<_>>())
    };
    let child = |scene: &mut Scene, id: &str, title: &str| {
        scene.event("session.created", json!({ "sessionID": id, "parentID": "ses_1", "title": title }));
        scene.event("session.execution.started", json!({ "sessionID": id }));
    };
    let ends = |scene: &mut Scene, how: &str| {
        scene.event("session.inbox.delivered", json!({ "inboxID": "msg_1" }));
        scene.event(how, json!({}));
        scene.told(OWN, json!({ "cost": 1.0 }));
    };
    scene.prompts("go");
    scene.told(PROMPT, json!({ "id": "msg_1" }));
    child(&mut scene, "ses_lost", "Never mind");
    assert_eq!(labels(&mut scene), None, "the prompt waits for it");
    ends(&mut scene, "session.execution.interrupted");
    assert_eq!(labels(&mut scene), None);

    scene.prompts("go");
    scene.told(PROMPT, json!({ "id": "msg_1" }));
    child(&mut scene, "ses_parser", "Read the parser");
    scene.event(
        "experimental.job.updated",
        job("job_1", "subagent", "Review the parser", Some("ses_parser"), "running"),
    );
    scene.event("experimental.job.updated", job("job_2", "shell", "Watch the build", None, "running"));
    assert_eq!(labels(&mut scene).unwrap(), ["Review the parser", "Watch the build"]);
    child(&mut scene, "ses_follow", "Review the follow-up");
    ends(&mut scene, "session.execution.succeeded");
    assert_eq!(labels(&mut scene).unwrap(), ["Review the follow-up", "Review the parser", "Watch the build"]);

    scene.event("session.execution.succeeded", json!({ "sessionID": "ses_follow" }));
    scene.event("experimental.job.updated", job("job_2", "shell", "", None, "completed"));
    assert_eq!(labels(&mut scene).unwrap(), ["Review the parser"]);
    // A server with something running is not started again for another limit.
    scene.bridge.limit = Some(100);
    scene.prompts("go");
    scene.told(PROMPT, json!({ "id": "msg_1" }));
    ends(&mut scene, "session.execution.succeeded");
    scene.event("experimental.job.updated", job("job_1", "subagent", "", None, "completed"));
    assert_eq!(labels(&mut scene).unwrap(), Vec::<String>::new());
    scene.prompts("go");
    assert!(matches!(scene.todo.last(), Some(Do::Start(_))));
}
