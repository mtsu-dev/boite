//! Moving a long foreground command to the background when a person writes to the turn.

use super::*;

fn bash(id: &str, input: Value) -> Vec<Value> {
    let block = json!({ "type": "tool_use", "id": id, "name": "Bash", "input": input });
    vec![
        stream(json!({ "type": "message_start", "message": { "id": "m1", "role": "assistant" } })),
        stream(json!({ "type": "content_block_start", "index": 0,
            "content_block": { "type": "tool_use", "id": id, "name": "Bash", "input": {} } })),
        json!({ "type": "assistant", "uuid": "a1", "message": { "id": "m1", "role": "assistant", "content": [block] } }),
        stream(json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" } })),
        stream(json!({ "type": "message_stop" })),
    ]
}

fn result_of(id: &str) -> Value {
    let content = json!([{ "type": "tool_result", "tool_use_id": id, "content": "ok" }]);
    json!({ "type": "user", "uuid": "u1", "message": { "content": content } })
}

fn steer(talk: &mut Talk, text: &str) -> (String, Vec<Value>) {
    let sent = talk.command(Command::Steer(Prompt { text: text.into(), is_user: true, ..Prompt::default() }));
    let id = sent.iter().find(|line| line["type"] == "user").unwrap()["uuid"].as_str().unwrap().into();
    (id, sent)
}

fn bg_request(sent: &[Value]) -> Option<(String, String)> {
    let line = sent.iter().find(|line| line["request"]["subtype"] == "background_tasks")?;
    let req = line["request_id"].as_str()?.into();
    let tool = line["request"]["tool_use_id"].as_str()?.into();
    Some((req, tool))
}

fn reply(request_id: &str, body: Value) -> Value {
    let mut response = json!({ "request_id": request_id });
    response.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
    json!({ "type": "control_response", "response": response })
}

#[test]
fn a_short_command_finishes_alone_without_background_tasks() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "echo hi" })));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    let (_, sent) = steer(&mut talk, "and wave");
    assert_eq!(bg_request(&sent), None, "must wait for the grace window");

    talk.reads([result_of("b1")]);
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn a_long_command_moves_to_the_background_after_the_grace_window() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let (_, sent) = steer(&mut talk, "and wave");
    assert_eq!(bg_request(&sent), None);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    let (req, tool) = bg_request(&woke).expect("expected background_tasks after grace");
    assert_eq!(tool, "b1");
    assert_eq!(talk.0.waits(), None);

    talk.reads([reply(&req, json!({ "subtype": "success", "response": { "backgrounded": true } }))]);
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn a_steer_after_the_grace_window_asks_at_once() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke), None, "nobody wrote yet");
    assert_eq!(talk.0.waits(), None);

    let (_, sent) = steer(&mut talk, "and wave");
    let (_, tool) = bg_request(&sent).expect("already past grace, ask immediately");
    assert_eq!(tool, "b1");
}

#[test]
fn a_powershell_command_also_moves_to_the_background() {
    let mut talk = begun();
    let block =
        json!({ "type": "tool_use", "id": "p1", "name": "PowerShell", "input": { "command": "Start-Sleep 30" } });
    talk.reads([
        stream(json!({ "type": "message_start", "message": { "id": "m1", "role": "assistant" } })),
        json!({ "type": "assistant", "uuid": "a1", "message": { "id": "m1", "role": "assistant", "content": [block] } }),
        stream(json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" } })),
        stream(json!({ "type": "message_stop" })),
    ]);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));
    let _ = steer(&mut talk, "hi");
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke).map(|(_, tool)| tool), Some("p1".into()));
}

#[test]
fn a_batch_with_another_pending_call_is_never_backgrounded() {
    let mut talk = begun();
    let b1 = json!({ "type": "tool_use", "id": "b1", "name": "Bash", "input": { "command": "sleep 30" } });
    let r1 = json!({ "type": "tool_use", "id": "r1", "name": "Read", "input": { "file_path": "a.txt" } });
    talk.reads([
        stream(json!({ "type": "message_start", "message": { "id": "m1", "role": "assistant" } })),
        stream(json!({ "type": "content_block_start", "index": 0,
            "content_block": { "type": "tool_use", "id": "b1", "name": "Bash", "input": {} } })),
        stream(json!({ "type": "content_block_start", "index": 1,
            "content_block": { "type": "tool_use", "id": "r1", "name": "Read", "input": {} } })),
        json!({ "type": "assistant", "uuid": "a1", "message": { "id": "m1", "role": "assistant", "content": [b1, r1] } }),
        stream(json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" } })),
        stream(json!({ "type": "message_stop" })),
    ]);
    let (_, sent) = steer(&mut talk, "and wave");
    assert_eq!(bg_request(&sent), None);
    assert_eq!(talk.0.waits(), None, "another call in the batch is still pending");

    // Once the sibling call finishes, only Bash remains and may now enter grace.
    talk.reads([result_of("r1")]);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke).map(|(_, tool)| tool), Some("b1".into()));
}

#[test]
fn a_command_already_in_the_background_is_left_alone() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30", "run_in_background": true })));
    let (_, sent) = steer(&mut talk, "and wave");
    assert_eq!(bg_request(&sent), None);
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn a_permission_prompt_holds_the_grace_window_until_answered() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    let _ = talk.asks("Bash", json!({ "input": { "command": "sleep 30" } }));
    assert_eq!(talk.0.waits(), None, "waiting for user approval does not eat grace");

    let (_, sent) = steer(&mut talk, "and wave");
    assert_eq!(bg_request(&sent), None);
    assert_eq!(talk.0.waits(), None);

    talk.command(Command::Answer { ask: "r1".into(), reply: Reply::Allow { always: false } });
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke).map(|(_, tool)| tool), Some("b1".into()));
}

#[test]
fn refusals_retry_up_to_fifteen_seconds_then_give_up() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let _ = steer(&mut talk, "and wave");

    let (_, mut sent) = talk.does(|codec, out| codec.woken(out));
    let mut attempts = 0;
    while let Some((req, tool)) = bg_request(&sent) {
        assert_eq!(tool, "b1");
        attempts += 1;
        let refusal = if attempts % 2 == 1 {
            json!({ "subtype": "success", "response": { "backgrounded": false } })
        } else {
            json!({ "subtype": "error", "error": "task not listed yet" })
        };
        talk.reads([reply(&req, refusal)]);
        if talk.0.waits().is_none() {
            break;
        }
        assert_eq!(talk.0.waits(), Some(Duration::from_secs(1)));
        sent = talk.does(|codec, out| codec.woken(out)).1;
    }
    assert_eq!(attempts, 16, "1 initial try + 15 retries at 1 s = 15 s cap");
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn task_started_triggers_an_immediate_retry() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let _ = steer(&mut talk, "and wave");

    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    let (req, _) = bg_request(&woke).unwrap();
    talk.reads([reply(&req, json!({ "subtype": "success", "response": { "backgrounded": false } }))]);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(1)));

    let started = json!({
        "type": "system", "subtype": "task_started", "task_id": "t1",
        "tool_use_id": "b1", "task_type": "local_bash", "is_backgrounded": false
    });
    let (_, retried) = talk.does(|codec, out| codec.line(&started.to_string(), out));
    assert_eq!(bg_request(&retried).map(|(_, tool)| tool), Some("b1".into()));
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn an_older_program_without_background_tasks_is_not_asked_again() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let _ = steer(&mut talk, "and wave");

    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    let (req, _) = bg_request(&woke).unwrap();
    talk.reads([reply(
        &req,
        json!({ "subtype": "error", "error": "Unsupported control request subtype: background_tasks",
            "error_code": "unsupported_request" }),
    )]);
    assert_eq!(talk.0.waits(), None, "must stop immediately when unsupported");

    talk.reads([result_of("b1")]);
    talk.reads(bash("b2", json!({ "command": "sleep 30" })));
    assert_eq!(talk.0.waits(), None, "must not ask again on the same process");
}

#[test]
fn an_interrupt_cancels_pending_backgrounding() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let _ = steer(&mut talk, "and wave");
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    talk.command(Command::Interrupt);
    assert_eq!(talk.0.waits(), None);
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke), None);
}

#[test]
fn a_post_tool_batch_hook_clears_foreground_wait() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    let hook = json!({
        "type": "control_request", "request_id": "h1",
        "request": { "subtype": "hook_callback", "callback_id": "PostToolBatch",
            "input": { "hook_event_name": "PostToolBatch", "tool_calls": [{ "tool_use_id": "b1" }] } }
    });
    talk.reads([hook]);
    assert!(talk.0.is_between());
    assert_eq!(talk.0.waits(), None, "must not block PostToolBatch release");
}

#[test]
fn makes_room_moves_a_command_for_a_queued_composer_message_and_stops_if_cancelled() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    // Wait out the grace window with no message yet.
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke), None);

    // Composer queues a message -> asks right away.
    let (_, sent) = talk.does(|codec, out| codec.makes_room(true, false, out));
    let (req, tool) = bg_request(&sent).expect("queued composer message should ask immediately past grace");
    assert_eq!(tool, "b1");

    // Refused once -> enters 1 s retry.
    talk.reads([reply(&req, json!({ "subtype": "success", "response": { "backgrounded": false } }))]);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(1)));

    // User removes the queued message -> stops retrying immediately.
    let (_, cleared) = talk.does(|codec, out| codec.makes_room(false, false, out));
    assert_eq!(bg_request(&cleared), None);
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn an_initial_prompt_without_started_event_does_not_background() {
    let mut talk = Talk::new(&Session::default());
    let _prompt = talk.prompt("build");
    talk.reads([init()]);
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));

    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke), None, "initial prompt is not a steer");
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn a_non_user_steer_does_not_background() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    // Letters from other agents and memory-guard notices leave is_user false.
    let sent =
        talk.command(Command::Steer(Prompt { text: "subagent finished".into(), added: Some(4), ..Prompt::default() }));
    assert_eq!(bg_request(&sent), None);
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke), None, "non-user steer must not background a command");
    assert_eq!(talk.0.waits(), None);
}

#[test]
fn an_external_ask_blocks_backgrounding_until_answered() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    // Direction 1: message queued before a root/secret ask appears.
    let _ = talk.does(|codec, out| codec.makes_room(true, false, out));
    let (_, blocked) = talk.does(|codec, out| codec.makes_room(false, true, out));
    assert_eq!(bg_request(&blocked), None);
    assert_eq!(talk.0.waits(), None, "external ask clears grace");

    // Even a direct user steer during the external ask does not background.
    let (_, sent) = steer(&mut talk, "and wave");
    assert_eq!(bg_request(&sent), None);
    assert_eq!(talk.0.waits(), None);

    // Direction 2: external ask answered -> re-enters grace and backgrounds after it.
    let _ = talk.does(|codec, out| codec.makes_room(true, false, out));
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)));
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    assert_eq!(bg_request(&woke).map(|(_, tool)| tool), Some("b1".into()));
}

#[test]
fn wait_kind_distinguishes_grace_retry_and_copy_wait() {
    let rules = Compaction { background: true, ..limited(200_000).compaction.unwrap() };
    let mut talk = Talk::new(&Session { compaction: Some(rules), ..Session::default() });
    let id = talk.prompt("build");
    talk.reads([state(&id, "started"), init()]);
    let block = json!({ "type": "tool_use", "id": "b1", "name": "Bash", "input": { "command": "sleep 30" } });
    talk.reads([
        stream(json!({ "type": "message_start", "message": { "id": "m1", "role": "assistant", "usage": { "input_tokens": 100 } } })),
        json!({ "type": "assistant", "uuid": "a1", "message": { "id": "m1", "role": "assistant", "content": [block] } }),
        stream(json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 10 } })),
        stream(json!({ "type": "message_stop" })),
    ]);
    let grace_kind = talk.0.wait_kind();
    assert_ne!(grace_kind, 0);

    // Transition to retry changes wait_kind.
    let _ = steer(&mut talk, "and wave");
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    let (req, _) = bg_request(&woke).unwrap();
    talk.reads([reply(&req, json!({ "subtype": "success", "response": { "backgrounded": false } }))]);
    let retry_kind = talk.0.wait_kind();
    assert_ne!(retry_kind, 0);
    assert_ne!(retry_kind, grace_kind);

    // PostToolBatch with missing tool_result switches to copy wait_kind.
    let hook = json!({
        "type": "control_request", "request_id": "h1",
        "request": { "subtype": "hook_callback", "callback_id": "PostToolBatch",
            "input": { "hook_event_name": "PostToolBatch", "tool_calls": [{ "tool_use_id": "b1" }] } }
    });
    talk.reads([hook]);
    let copy_kind = talk.0.wait_kind();
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(1)));
    assert_ne!(copy_kind, 0);
    assert_ne!(copy_kind, grace_kind);
    assert_ne!(copy_kind, retry_kind);
}

#[test]
fn retry_window_stops_after_fifteen_seconds_of_wall_time() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let _ = steer(&mut talk, "and wave");
    let (_, woke) = talk.does(|codec, out| codec.woken(out));
    let (req, _) = bg_request(&woke).unwrap();

    // Simulate 16 seconds elapsed since first_asked via persisted state roundtrip.
    let mut saved: Value = serde_json::from_str(talk.0.save().get()).unwrap();
    saved["turn"]["foreground"]["first_asked"] = json!(api::Time::now().0 - 16_000);
    let mut restored: Claude = serde_json::from_value(saved).unwrap();
    let mut out = Out::default();
    restored.line(
        &reply(&req, json!({ "subtype": "success", "response": { "backgrounded": false } })).to_string(),
        &mut out,
    );
    assert_eq!(restored.waits(), None, "must give up once 15 s wall clock elapsed");
}

#[test]
fn withdrawing_a_queued_message_resets_the_retry_window_for_a_later_message() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let _ = talk.does(|codec, out| codec.woken(out));

    // Queue a message -> refused -> enters retry, then user withdraws it.
    let (_, sent) = talk.does(|codec, out| codec.makes_room(true, false, out));
    let (req, _) = bg_request(&sent).unwrap();
    talk.reads([reply(&req, json!({ "subtype": "success", "response": { "backgrounded": false } }))]);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(1)));

    let mut saved: Value = serde_json::from_str(talk.0.save().get()).unwrap();
    saved["turn"]["foreground"]["first_asked"] = json!(api::Time::now().0 - 16_000);
    let mut restored: Claude = serde_json::from_value(saved).unwrap();

    // User withdraws the message -> resets tries and first_asked.
    let mut out = Out::default();
    restored.makes_room(false, false, &mut out);
    assert_eq!(restored.waits(), None);

    // A later message queued on the same command gets a fresh retry window and asks immediately.
    let mut out = Out::default();
    restored.makes_room(true, false, &mut out);
    let sent: Vec<Value> = out.stdin.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    assert_eq!(bg_request(&sent).map(|(_, tool)| tool), Some("b1".into()));
}

#[test]
fn backgrounding_preserves_tool_id_from_foreground_task_started() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    let started = json!({
        "type": "system", "subtype": "task_started", "task_id": "t1",
        "tool_use_id": "b1", "task_type": "local_bash", "is_backgrounded": false
    });
    talk.reads([started]);

    let changed = json!({
        "type": "system", "subtype": "background_tasks_changed",
        "tasks": [{ "task_id": "t1", "task_type": "local_bash", "description": "sleep 30" }]
    });
    let events = talk.reads([changed]);
    let bg = events.into_iter().find_map(|event| match event {
        Event::Background(tasks) => Some(tasks),
        _ => None,
    });
    let tasks = bg.expect("expected Event::Background");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, "t1");
    assert_eq!(tasks[0].tool_id.as_deref(), Some("b1"));
}

#[test]
fn consecutive_commands_get_distinct_wait_keys() {
    let mut talk = begun();
    talk.reads(bash("b1", json!({ "command": "echo one" })));
    let first = talk.0.wait_kind();
    assert_ne!(first, 0);

    talk.reads([result_of("b1")]);
    talk.reads(bash("b2", json!({ "command": "echo two" })));
    let second = talk.0.wait_kind();
    assert_ne!(second, 0);
    assert_ne!(first, second, "each foreground command must get a fresh grace deadline");
}

#[test]
fn a_file_copy_gate_holds_the_grace_window_until_freed() {
    let mut talk = begun();
    talk.0.holds_calls();
    talk.reads(bash("b1", json!({ "command": "sleep 30" })));
    assert_eq!(talk.0.waits(), None, "grace timer must not start while files are still being copied");

    let mut out = Out::default();
    talk.0.makes_room(true, false, &mut out);
    assert!(out.stdin.is_empty());

    talk.0.frees_calls(&mut out);
    assert_eq!(talk.0.waits(), Some(Duration::from_secs(3)), "grace window starts once the copy gate opens");
    talk.0.woken(&mut out);
    let sent: Vec<Value> = out.stdin.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    assert_eq!(bg_request(&sent).map(|(_, tool)| tool), Some("b1".into()));
}

#[test]
fn frees_calls_does_not_allow_held_hooks_after_interrupt_or_turn_end() {
    let pre_tool = |id: &str| {
        json!({
            "type": "control_request",
            "request_id": id,
            "request": { "subtype": "hook_callback", "callback_id": "PreToolUse", "input": {} }
        })
    };

    // Interrupted turn: frees_calls must drop the gate without answering PreToolUse.
    let mut talk = begun();
    talk.0.holds_calls();
    talk.reads(bash("b1", json!({ "command": "echo hi > out.txt" })));
    talk.reads([pre_tool("hook-int")]);
    talk.0.command(Command::Interrupt, &mut Out::default());
    let mut out = Out::default();
    talk.0.frees_calls(&mut out);
    assert!(!talk.0.is_holding());
    assert!(out.stdin.is_empty(), "interrupted turn must not release held PreToolUse hook: {}", out.stdin);

    // Ended turn: frees_calls must not send a stale control_response.
    let mut talk = begun();
    talk.0.holds_calls();
    talk.reads(bash("b1", json!({ "command": "echo hi > out.txt" })));
    talk.reads([pre_tool("hook-end")]);
    talk.reads([json!({ "type": "result", "subtype": "success", "is_error": false })]);
    let mut out = Out::default();
    talk.0.frees_calls(&mut out);
    assert!(!talk.0.is_holding());
    assert!(out.stdin.is_empty(), "ended turn must not send stale PreToolUse response: {}", out.stdin);
}
