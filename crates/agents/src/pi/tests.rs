mod beside;
mod cached;
mod levels;
mod waits;
use super::*;
use crate::{About, Attachment, Failure, Launch, Outcome, Reply};
use api::{
    logs::Level,
    messages::{Part, ToolStatus, Trigger},
    questions::QuestionAnswer,
    threads::Phase,
};

/// A conversation with a pi that this test plays. It goes through a save before each line, as after a restart.
struct Talk {
    pi: Pi,
    /// The orders nobody answered yet.
    asked: Vec<Value>,
}

type Said = (Vec<Event>, Vec<String>);

fn part(event: &Event) -> &Part {
    let Event::Part(part) = event else { panic!("{event:?}") };
    &part.0
}

impl Talk {
    fn new(session: &Session) -> Self {
        let mut out = Out::default();
        let mut talk = Self { pi: Pi::open(session, &mut out), asked: vec![] };
        talk.said(out);
        talk
    }

    /// At rest, on `a/b` at `medium`.
    fn open(session: &Session) -> Self {
        let mut talk = Self::new(session);
        talk.does("get_commands", json!({ "commands": [] }));
        talk.does("get_state", state("b", false));
        if session.asked_model().is_some() {
            talk.does("get_available_models", json!({ "models": [model("b"), model("c")] }));
        }
        talk
    }

    /// The same, in a run.
    fn running(session: &Session) -> Self {
        let mut talk = Self::open(session);
        assert_eq!(talk.tell(prompt("go")), (vec![Event::phase(Phase::Waiting)], vec!["prompt".into()]));
        assert_eq!(talk.does("prompt", json!({})).1, ["get_state"]);
        assert_eq!(talk.does("get_state", state("b", true)), (vec![], vec![]));
        talk
    }

    /// What it asked, and what kinds of orders those were.
    fn said(&mut self, out: Out) -> Said {
        let orders: Vec<Value> = out.stdin.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let kinds = orders.iter().map(|order| text(&order["type"])).collect();
        self.asked.extend(orders);
        (out.events, kinds)
    }

    fn hear(&mut self, line: Value) -> Said {
        self.pi = serde_json::from_str(self.pi.save().get()).unwrap();
        let mut out = Out::default();
        self.pi.line(&line.to_string(), &mut out);
        self.said(out)
    }

    fn tell(&mut self, command: Command) -> Said {
        let mut out = Out::default();
        self.pi.command(command, &mut out);
        self.said(out)
    }

    fn order(&mut self, kind: &str) -> Value {
        let at = self.asked.iter().position(|order| order["type"] == kind);
        self.asked.remove(at.unwrap_or_else(|| panic!("no {kind} in {:?}", self.asked)))
    }

    /// pi did what the oldest order of a kind says.
    fn does(&mut self, kind: &str, data: Value) -> Said {
        let id = self.order(kind)["id"].clone();
        self.hear(json!({ "type": "response", "id": id, "command": kind, "success": true, "data": data }))
    }

    fn refuses(&mut self, kind: &str, why: &str) -> Said {
        let id = self.order(kind)["id"].clone();
        self.hear(json!({ "type": "response", "id": id, "command": kind, "success": false, "error": why }))
    }

    fn adapts(&mut self, from: &Session, to: &Session) -> bool {
        self.pi.adapt(from, to, &mut Out::default())
    }
}

fn session() -> Session {
    let kept = Some("/kept/t".into());
    Session { kept, additions: "/own".into(), name: Some("n".into()), ..Session::default() }
}

fn on(model: &str, effort: Option<&str>) -> Session {
    Session { model: Some(model.into()), effort: effort.map(String::from), ..session() }
}

fn model(id: &str) -> Value {
    json!({ "provider": "a", "id": id, "name": id.to_uppercase(), "input": ["text"], "reasoning": true,
        "contextWindow": 1000 })
}

fn state(id: &str, streams: bool) -> Value {
    json!({ "model": model(id), "thinkingLevel": "medium", "isStreaming": streams, "sessionId": "n" })
}

fn prompt(text: &str) -> Command {
    Command::Prompt(Prompt { text: text.into(), ..Prompt::default() })
}

fn settled() -> Value {
    json!({ "type": "agent_settled" })
}

fn why(events: &[Event]) -> (Failure, &str) {
    let Some(Event::Done(Outcome::Failed { why, message })) = events.last() else { panic!("{events:?}") };
    (*why, message)
}

#[test]
fn a_turn_is_over_when_pi_has_settled_and_counted() {
    let mut talk = Talk::new(&session());
    let (events, _) = talk.does("get_commands", json!({ "commands": [{ "name": "skill:x", "description": "X" }, {}] }));
    let Event::Commands(commands) = &events[0] else { panic!("{events:?}") };
    assert_eq!((commands.len(), &*commands[0].name), (1, "skill:x"));
    let (events, _) = talk.does("get_state", state("b", false));
    assert_eq!(events, [Event::Session { id: "n".into(), resume_at: None }]);

    talk.tell(prompt("go"));
    talk.does("prompt", json!({}));
    talk.does("get_state", state("b", true));
    let piece =
        |kind: &str| json!({ "type": "message_update", "assistantMessageEvent": { "type": kind, "delta": "x" } });
    assert_eq!(talk.hear(piece("thinking_delta")).0, [Event::Thinking("x".into())]);
    assert_eq!(talk.hear(piece("text_delta")).0, [Event::Text("x".into())]);
    talk.hear(
        json!({ "type": "tool_execution_start", "toolCallId": "c", "toolName": "bash", "args": { "command": "ls" } }),
    );
    let result = json!({ "content": [{ "type": "text", "text": "one" }, { "type": "image" }] });
    let (events, _) =
        talk.hear(json!({ "type": "tool_execution_end", "toolCallId": "c", "toolName": "bash", "result": result }));
    let Event::Tool(tool) = &events[0] else { panic!("{events:?}") };
    assert_eq!((tool.status, tool.output.as_deref()), (ToolStatus::Done, Some("one\n[image]")));
    assert_eq!(tool.input["command"], "ls");

    let used = json!({ "input": 3, "output": 2, "cacheRead": 10, "cacheWrite": 4, "cacheWrite1h": 9, "cost": { "total": 0.5 } });
    let answer =
        json!({ "type": "message_end", "message": { "role": "assistant", "usage": used, "stopReason": "stop" } });
    talk.hear(answer.clone());
    let (events, _) = talk.hear(answer);
    let Event::Usage(used) = &events[0] else { panic!("{events:?}") };
    assert_eq!((used.input_tokens, used.cache_write_hour_tokens, used.cost_usd_equivalent), (6, Some(8), Some(1.0)));

    assert_eq!(talk.hear(settled()).1, ["get_session_stats"]);
    let stats = json!({ "contextUsage": { "tokens": 19, "contextWindow": 1000 }, "sessionFile": "/kept/t/1_n.jsonl" });
    let expected = [
        Event::Context { tokens: 19, window: Some(1000), breakdown: None },
        Event::Wrote("/kept/t/1_n.jsonl".into()),
        Event::Done(Outcome::Done),
    ];
    assert_eq!(talk.does("get_session_stats", stats).0, expected);
}

#[test]
fn an_extension_can_take_the_prompt_and_then_there_is_no_run() {
    let mut talk = Talk::open(&session());
    talk.tell(prompt("/theirs"));
    // What it says of itself is all there is to read.
    let notice = json!({ "type": "extension_ui_request", "id": "1", "method": "notify", "message": "done" });
    let (events, _) = talk.hear(notice);
    assert!(matches!(part(&events[0]), Part::Text(text) if text.text == "pi: done"), "{events:?}");
    assert_eq!(talk.does("prompt", json!({ "disposition": "handled" })).1, ["get_session_stats"]);
    assert_eq!(talk.refuses("get_session_stats", "no").0, [Event::Done(Outcome::Done)]);

    // An older one does not say so, but it does nothing.
    talk.tell(prompt("/theirs"));
    talk.does("prompt", json!({}));
    assert_eq!(talk.does("get_state", state("b", false)).1, ["get_session_stats"]);
    // It can even be over before pi says that it takes the prompt.
    talk.does("get_session_stats", json!({}));
    talk.tell(prompt("quick"));
    assert_eq!(talk.hear(settled()), (vec![], vec![]));
    assert_eq!(talk.does("prompt", json!({})).1, ["get_session_stats"]);
}

#[test]
fn what_pi_accepts_waits_until_it_reads_it() {
    let mut talk = Talk::running(&session());
    let more = |mark, text: &str| Command::Steer(Prompt { text: text.into(), added: Some(mark), ..Prompt::default() });
    let reads = |text: &str| {
        let content = json!([{ "type": "text", "text": text }]);
        json!({ "type": "message_start", "message": { "role": "user", "content": content } })
    };
    talk.tell(more(-7, "/look"));
    talk.tell(more(-8, "and there"));
    assert_eq!(talk.does("steer", json!({ "disposition": "queued" })).0, []);
    assert_eq!(talk.hear(reads("go")).0, [], "that is the prompt of the turn");
    assert_eq!(talk.hear(reads("Look at all of it")).0, [Event::Taken(-7)], "pi knows what the command stands for");
    assert_eq!(talk.refuses("steer", "no").0, [Event::Untold(-8)]);
    assert_eq!(talk.hear(reads("of an extension")).0, []);
    talk.tell(more(-9, "/ext"));
    assert_eq!(talk.does("steer", json!({ "disposition": "handled" })).0, [Event::Taken(-9)]);
}

#[test]
fn a_stop_waits_until_pi_has_left_the_run() {
    let mut talk = Talk::running(&session());
    assert_eq!(talk.tell(Command::Interrupt).1, ["abort"]);
    assert_eq!(talk.does("abort", json!({})).1, ["get_state"]);
    assert_eq!(talk.does("get_state", state("b", false)).0, [Event::Done(Outcome::Stopped)]);

    // What was added would begin another run.
    let mut talk = Talk::running(&session());
    let more = Command::Steer(Prompt { text: "more".into(), ..Prompt::default() });
    assert_eq!(talk.tell(more.clone()).1, ["steer"]);
    talk.does("steer", json!({}));
    assert_eq!(talk.tell(Command::Interrupt).1, ["clear_queue"]);
    assert_eq!(talk.does("clear_queue", json!({})).1, ["abort"]);
    assert_eq!((talk.pi.steers(), talk.tell(more).1), (false, vec![]), "nothing is added to a run that ends");
    assert_eq!(talk.hear(settled()).0.last(), Some(&Event::Done(Outcome::Stopped)));

    // Nothing was said to pi yet.
    let mut talk = Talk::new(&session());
    talk.tell(prompt("go"));
    let (events, orders) = talk.tell(Command::Interrupt);
    assert_eq!((events, orders), (vec![Event::Done(Outcome::Stopped)], vec![]));
}

#[test]
fn it_changes_model_and_effort_before_the_prompt_that_wants_them() {
    let first = on("a/b", None);
    let mut talk = Talk::open(&first);
    let second = on("a/c", None);
    assert!(talk.adapts(&first, &second));
    assert_eq!(talk.tell(prompt("go")).1, ["set_model"]);
    let order = talk.asked.last().unwrap();
    assert_eq!((&order["provider"], &order["modelId"]), (&json!("a"), &json!("c")));
    assert_eq!(talk.does("set_model", model("c")).1, ["get_state"]);
    assert_eq!(talk.does("get_state", state("c", false)).1, ["prompt"]);
    talk.does("prompt", json!({ "disposition": "handled" }));
    talk.does("get_session_stats", json!({}));

    // Its own model is only known to a new process, and one it never listed too.
    assert!(!talk.adapts(&second, &session()));
    assert!(!talk.adapts(&second, &on("x/y", None)));
    // As is one whose name another provider has since.
    let by = |vendor: &str| Session { vendor: Some(vendor.into()), ..on("a/c/d", None) };
    let mut talk = Talk::new(&by("a"));
    talk.does("get_commands", json!({}));
    talk.does("get_state", state("c/d", false));
    talk.does("get_available_models", json!({ "models": [model("c/d")] }));
    assert!(talk.adapts(&by("a"), &by("a")));
    assert!(!talk.adapts(&by("a"), &by("a/c")));

    let low = on("a/b", Some("low"));
    let mut talk = Talk::open(&low);
    assert_eq!(talk.tell(prompt("go")).1, ["set_thinking_level"]);
    assert_eq!(talk.does("set_thinking_level", json!({})).1, ["prompt"]);
    talk.does("prompt", json!({ "disposition": "handled" }));
    talk.does("get_session_stats", json!({}));
    assert!(talk.adapts(&low, &on("a/b", Some("medium"))));
    assert_eq!(talk.tell(prompt("go")).1, ["set_thinking_level"]);
    let events = talk.refuses("set_thinking_level", "no such level").0;
    assert_eq!(why(&events), (Failure::Other, "no such level"));
    // The next prompt has it try again, if it comes before this process is over.
    assert!(talk.pi.is_spent());
    assert_eq!(talk.tell(prompt("go")).1, ["get_state"]);
    assert!(!talk.pi.is_spent());
}

#[test]
fn a_model_pi_does_not_list_is_refused() {
    let session = Session { vendor: Some("a".into()), ..on("a/z", None) };
    let mut talk = Talk::new(&session);
    talk.does("get_commands", json!({}));
    talk.does("get_state", state("b", false));
    talk.tell(prompt("go"));
    let (events, _) = talk.does("get_available_models", json!({ "models": [model("b")] }));
    let expected = "pi started on a/b and does not list a/z: its models changed or its provider is no longer signed \
                    in; refresh the models list";
    assert_eq!(why(&events), (Failure::Other, expected));
}

#[test]
fn images_go_only_to_a_model_that_sees_them() {
    let mut talk = Talk::open(&session());
    let image =
        Attachment::Image { mime_type: "image/png".into(), path: "a.png".into(), data: "AAAA".into(), name: None };
    let with_image = || Command::Prompt(Prompt { attachments: vec![image.clone()], ..Prompt::default() });
    assert_eq!(talk.tell(with_image()).1, ["get_state"]);
    let (events, _) = talk.does("get_state", state("b", false));
    assert_eq!(why(&events).1, "B takes no images: send the prompt without them");
    talk.tell(with_image());
    let mut sees = state("b", false);
    sees["model"]["input"] = json!(["text", "image"]);
    talk.does("get_state", sees);
    assert_eq!(talk.order("prompt")["images"], json!([{ "type": "image", "data": "AAAA", "mimeType": "image/png" }]));
}

#[test]
fn the_dialogs_of_an_extension_are_questions() {
    let mut talk = Talk::running(&session());
    let ask = |id: &str, method: &str, more: Value| {
        let mut told = json!({ "type": "extension_ui_request", "id": id, "method": method, "title": "T" });
        told.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        told
    };
    let (events, _) = talk.hear(ask("1", "select", json!({ "options": ["x", "y"], "message": "M" })));
    let Event::Ask(asked) = &events[0] else { panic!("{events:?}") };
    let About::Question { text, options, allow_text: false, waits: true, .. } = &asked.about else {
        panic!("{asked:?}")
    };
    assert_eq!((&**text, &*options[1].label), ("T\n\nM", "y"));
    let chosen =
        |id: &str| Reply::Answered(QuestionAnswer { option_ids: vec![id.into()], ..QuestionAnswer::default() });
    talk.tell(Command::Answer { ask: "1".into(), reply: chosen("1") });
    assert_eq!(
        talk.order("extension_ui_response"),
        json!({ "type": "extension_ui_response", "id": "1", "value": "y" })
    );

    talk.hear(ask("2", "confirm", json!({})));
    talk.tell(Command::Answer { ask: "2".into(), reply: chosen("yes") });
    assert_eq!(talk.order("extension_ui_response")["confirmed"], true);

    // The extension takes the words as they are, whoever gave them.
    talk.hear(ask("5", "input", json!({})));
    let given = QuestionAnswer { text: Some("main".into()), by_script: Some(true), ..QuestionAnswer::default() };
    talk.tell(Command::Answer { ask: "5".into(), reply: Reply::Answered(given) });
    assert_eq!(talk.order("extension_ui_response")["value"], "main");

    // It waits only for a while, and pi goes on.
    talk.hear(ask("3", "input", json!({ "timeout": 50 })));
    talk.hear(ask("4", "input", json!({})));
    assert_eq!(talk.hear(json!({ "type": "turn_end" })).0, [Event::Withdraw("3".into())]);
    let (events, orders) = talk.tell(Command::Interrupt);
    assert_eq!(
        (events, orders),
        (vec![Event::Withdraw("4".into())], vec!["extension_ui_response".into(), "abort".into()])
    );
    // Nobody is there to answer.
    talk.order("extension_ui_response");
    talk.hear(ask("5", "confirm", json!({})));
    assert_eq!(talk.order("extension_ui_response")["cancelled"], true);
}

#[test]
fn a_failure_counts_only_once_pi_gives_up() {
    let mut talk = Talk::running(&session());
    let failed = |why: &str| json!({ "type": "message_end", "message": { "role": "assistant", "stopReason": "error", "errorMessage": why } });
    talk.hear(failed("529 overloaded"));
    let (events, _) = talk.hear(json!({ "type": "auto_retry_start", "attempt": 1, "maxAttempts": 3 }));
    assert_eq!(events, [Event::Progress { phase: Phase::Retrying, detail: Some("1/3".into()) }]);
    talk.hear(json!({ "type": "auto_retry_end", "success": false, "finalError": "529 overloaded" }));
    talk.hear(settled());
    assert_eq!(
        why(&talk.does("get_session_stats", json!({ "sessionFile": "f" })).0),
        (Failure::Busy, "529 overloaded")
    );
    for (message, expected) in [
        ("No API key found for a", Failure::SignedOut),
        ("You hit your usage limit", Failure::Limit { resets_at: None }),
        ("it broke", Failure::Other),
    ] {
        talk.tell(prompt("go"));
        assert_eq!(why(&talk.refuses("prompt", message).0), (expected, message));
    }
}

#[test]
fn a_summary_says_how_much_is_left() {
    let mut talk = Talk::open(&session());
    assert_eq!(talk.tell(Command::Compact).1, ["compact"]);
    assert!(!talk.pi.hears());
    let (events, orders) = talk.does("compact", json!({ "tokensBefore": 900, "estimatedTokensAfter": 90 }));
    let Part::Compaction { trigger, pre_tokens, background, .. } = part(&events[0]) else { panic!("{events:?}") };
    assert_eq!((trigger, pre_tokens, background), (&Trigger::Manual, &Some(900), &None));
    assert_eq!(orders, ["get_session_stats"]);
    talk.does("get_session_stats", json!({}));

    talk.tell(Command::Compact);
    let (events, _) = talk.refuses("compact", "Nothing to compact (session too small)");
    assert!(matches!(part(&events[0]), Part::Notice { .. }), "{events:?}");
    talk.does("get_session_stats", json!({}));

    talk.tell(prompt("go"));
    talk.does("prompt", json!({}));
    let entry = json!({ "type": "compaction", "tokensBefore": 900, "details": { "boiteBackground": true } });
    let (events, _) = talk.hear(json!({ "type": "entry_appended", "entry": entry }));
    let Part::Compaction { background: Some(true), .. } = part(&events[0]) else { panic!("{events:?}") };
    let answer = json!({ "role": "assistant", "usage": { "input": 80, "output": 5 }, "stopReason": "stop" });
    let (events, _) = talk.hear(json!({ "type": "message_end", "message": answer }));
    assert_eq!(events.last(), Some(&Event::Context { tokens: 85, window: Some(1000), breakdown: None }));
}

#[test]
fn a_summary_of_the_last_process_is_measured_by_the_first_answer() {
    for pending in [None, Some(false), Some(true)] {
        let measured = Some(threads::Context { pending, ..threads::Context::default() });
        let mut talk = Talk::running(&Session { measured, ..session() });
        let answer = json!({ "role": "assistant", "usage": { "input": 80, "output": 5 }, "stopReason": "toolUse" });
        let (events, _) = talk.hear(json!({ "type": "message_end", "message": answer }));
        let measures = events.contains(&Event::Context { tokens: 85, window: Some(1000), breakdown: None });
        assert_eq!(measures, pending == Some(true), "{events:?}");
    }
}

#[test]
fn what_went_wrong_beside_the_answer_is_in_the_log() {
    let mut talk = Talk::open(&session());
    let error = json!({ "type": "extension_error", "extensionPath": "/x.ts", "error": "it broke" });
    let warned = |text: &str| vec![Event::Log(Level::Warn, text.into())];
    assert_eq!(talk.hear(error).0, warned("pi extension /x.ts: it broke"));
    let notice = json!({ "type": "extension_ui_request", "id": "1", "method": "notify", "message": "loaded" });
    assert_eq!(talk.hear(notice).0, [Event::Log(Level::Info, "pi extension: loaded".into())]);

    let mut talk = Talk::running(&session());
    let mut end =
        json!({ "type": "compaction_end", "reason": "threshold", "aborted": false, "errorMessage": "no key" });
    assert_eq!(talk.hear(end.clone()).0, warned("pi: the automatic compaction failed: no key"));
    end["errorMessage"] = Value::Null;
    assert_eq!(talk.hear(end.clone()).0, warned("pi: the automatic compaction failed: no reason given"));
    end["aborted"] = json!(true);
    assert_eq!(talk.hear(end).0, []);
}

#[test]
fn one_question_apart_has_nothing_but_the_model() {
    let args = ["--mode", "rpc", "--extension", "/x.mjs", "--verbose"].map(String::from).to_vec();
    let session = Session { bare: true, args, effort: Some("low".into()), kept: None, ..on("a/b", None) };
    let Launch { args, files, .. } = launch(&session);
    let expected = "--verbose --mode rpc --no-tools --no-mcp --no-extensions --no-context-files --no-skills \
                    --no-prompt-templates --append-system-prompt  --no-session --model a/b --thinking low";
    assert_eq!((args.join(" "), files.len()), (expected.into(), 0));
    let mut talk = Talk::new(&session);
    talk.does("get_state", state("b", false));
    talk.does("get_available_models", json!({ "models": [model("b")] }));
    assert_eq!(talk.tell(prompt("go")).1, ["set_thinking_level"]);
}
