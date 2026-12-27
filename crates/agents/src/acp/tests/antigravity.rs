//! Antigravity, whose failures are its answer, and whose files say what the protocol does not.

use super::*;
use crate::{Attachment, Look, Step};
use api::messages::NativeStatus;

const PROGRAM: &str = "/agents/agy_acp_server.par";

fn open() -> Talk {
    let info = json!({ "name": "agy", "version": "1.4.5" });
    Talk::answering(&session(PROGRAM, &["--uid="]), info, json!({ "sessionId": "s" })).0
}

impl Talk {
    /// Without an answer to what it looks for.
    fn bare(&mut self, act: impl FnOnce(&mut dyn Codec, &mut Out)) -> Out {
        let mut out = Out::default();
        act(&mut *self.codec, &mut out);
        out
    }

    fn sees(&mut self, seen: Seen) -> Out {
        self.bare(|codec, out| codec.seen(seen, out))
    }
}

#[test]
fn it_is_told_who_asks_and_what_to_leave_out() {
    let (mut talk, sent) = Talk::open(&session(PROGRAM, &["--uid="]));
    assert_eq!(only(&sent).1["clientInfo"]["name"], "zed");
    let (_, sent) = talk.answers(json!({ "agentInfo": { "name": "agy", "version": "1.4.5" } }));
    let off = json!({ "antigravity": { "disabledTools": ["run_workflow", "invoke_subagent"] } });
    assert_eq!(only(&sent).1["_meta"], off);
}

#[test]
fn its_calls_and_its_questions_are_those_of_any_agent() {
    let mut talk = open();
    assert_eq!(talk.line("Open https://accounts.google.com/o/oauth2 to sign in"), (vec![], vec![]));
    let done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c", "status": "completed", "title": "Run ls",
        "rawInput": { "CommandLine": "ls" }, "rawOutput": { "combinedOutput": "notes.md\n", "exitCode": 0 } });
    let events = talk.says(done.clone());
    assert_eq!(
        (&card(&events).input["command"], card(&events).output.as_deref()),
        (&json!("ls"), Some("notes.md\n[exit 0]"))
    );
    assert_eq!(talk.says(done), [], "a call ends once");

    let options = json!([{ "optionId": "a", "name": "This one", "kind": "allow_once" }]);
    let (events, _) = talk.asks(json!({ "toolCallId": "interaction_1", "title": "Which one?" }), options);
    let [Event::Ask(ask)] = &events[..] else { panic!("{events:?}") };
    assert!(
        matches!(&ask.about, About::Question { text, options, waits: true, .. } if text == "Which one?" && options.len() == 1)
    );
    let answer = QuestionAnswer { option_ids: vec!["a".into()], ..QuestionAnswer::default() };
    let (_, sent) = talk.command(Command::Answer { ask: "7".into(), reply: Reply::Answered(answer) });
    assert_eq!(sent[0]["result"]["outcome"]["optionId"], "a");
}

#[test]
fn an_answer_that_has_begun_makes_no_way() {
    let mut talk = open();
    let yields = |talk: &mut Talk| talk.bare(|codec, out| codec.yields(out)).stdin;
    talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "c", "status": "completed" }));
    talk.text("So");
    assert_eq!(yields(&mut talk), "");
    talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "d", "status": "completed" }));
    assert!(yields(&mut talk).contains("session/cancel"));
}

#[test]
fn an_image_it_takes_no_block_of_goes_as_a_file() {
    let mut talk = open();
    let image = |kind: &str| Attachment::Image {
        mime_type: format!("image/{kind}"),
        path: format!("/files/{kind}"),
        data: "R0lG".into(),
        name: Some(format!("clip.{kind}")),
    };
    let attachments = vec![image("png"), image("gif")];
    talk.answers(json!({ "stopReason": "end_turn" }));
    let (_, sent) = talk.command(Command::Prompt(Prompt { text: "look".into(), attachments, ..Prompt::default() }));
    let blocks = sent[0]["params"]["prompt"].as_array().unwrap();
    assert_eq!((blocks.len(), &blocks[1]["mimeType"]), (2, &json!("image/png")));
    let file = json!({ "name": "clip.gif", "path": "/files/gif", "mimeType": "image/gif", "bytes": 3 });
    assert!(blocks[0]["text"].as_str().unwrap().ends_with(&file.to_string()), "{blocks:?}");
}

#[test]
fn its_last_words_may_be_a_failure() {
    let mut talk = open();
    assert_eq!(talk.text("Agent execution error: is what I looked for."), []);
    let events = talk.says(json!({ "sessionUpdate": "tool_call", "toolCallId": "d", "title": "Look" }));
    assert!(matches!(&events[..], [Event::Text(_), Event::Tool(_)]), "{events:?}");
    talk.text("Usage Limit Reached\n\nYou have reached");
    assert_eq!(talk.text(" your current quota for this period."), []);
    let (events, _) = talk.answers(json!({ "stopReason": "end_turn" }));
    assert_eq!(failed(&events).0, Failure::Limit { resets_at: None });
    assert!(!talk.codec.is_spent());

    talk.command(prompt("again"));
    let note = "Note: browser automation is unavailable this session (chrome-devtools-mcp).\n\n";
    assert!(matches!(&talk.text(note)[..], [Event::Progress { phase: Phase::Working, detail: Some(_) }]));
    assert_eq!(talk.logged.last(), Some(&format!("Warn {}", note.trim())));
    assert_eq!(talk.text("Half an answer. "), [Event::Text("Half an answer. ".into())]);

    // Only its own last words are one, and only at an end that says nothing else.
    let error = "Agent execution error: Error 503, Message: Backend busy, Status: UNAVAILABLE";
    let chunk = json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": error } });
    let of_another = json!({ "method": "session/update", "params": { "sessionId": "t", "update": chunk } });
    assert_eq!(talk.line(&of_another.to_string()).0, [Event::Text(error.into())]);
    assert_eq!(talk.answers(json!({ "stopReason": "end_turn" })).0, [Event::Done(Outcome::Done)]);
    talk.command(prompt("again"));
    talk.text(error);
    let (events, _) = talk.answers(json!({ "stopReason": "max_tokens" }));
    assert_eq!(events[0], Event::Text(error.into()));
    assert_eq!(failed(&events), (Failure::Other, "the agent stopped: max_tokens"));
    talk.command(prompt("again"));
    let call = |kind: &str| json!({ "sessionUpdate": kind, "toolCallId": "r", "title": "Read", "status": "completed" });
    talk.says(call("tool_call"));
    error.split_inclusive(' ').for_each(|piece| assert_eq!(talk.text(piece), []));
    talk.says(call("tool_call_update"));
    assert_eq!(failed(&talk.answers(json!({ "stopReason": "end_turn" })).0).0, Failure::Busy);
}

#[test]
fn a_failure_that_comes_with_a_stop_is_not_its_answer() {
    let mut talk = open();
    talk.text("Working.");
    talk.command(Command::Interrupt);
    talk.text("Agent execution error: Error 503, Message: Backend busy, Status: UNAVAILABLE");
    let (events, _) = talk.answers(json!({ "stopReason": "end_turn" }));
    assert_eq!(events, [Event::Done(Outcome::Stopped)]);
}

#[test]
fn a_silent_end_is_looked_for_in_its_files() {
    let mut talk = open();
    talk.answers(json!({ "stopReason": "end_turn" }));
    talk.bare(|codec, out| codec.command(prompt("again"), out));
    let before = talk.codec.looks();
    assert_eq!(before, Some(Look::LastStep { conversation: "s".into(), after: None }));
    let sent = talk.sees(Seen::LastStep(Step { at: Some(2), ..Step::default() })).stdin;
    let sent: Value = serde_json::from_str(sent.trim()).unwrap();
    assert_eq!(sent["method"], "session/prompt");
    let end = json!({ "id": sent["id"], "result": { "stopReason": "end_turn" } }).to_string();
    let out = talk.bare(|codec, out| codec.line(&end, out));
    assert_eq!(talk.codec.looks(), Some(Look::LastStep { conversation: "s".into(), after: Some(2) }));
    assert_eq!(out.events, []);
    let step = Step {
        at: Some(3),
        error: Some("Error 429, Message: Too many requests, Status: RESOURCE_EXHAUSTED".into()),
        answered: false,
    };
    let events = talk.sees(Seen::LastStep(step)).events;
    assert_eq!(failed(&events).0, Failure::Limit { resets_at: None });
}

/// Its call ends once they are launched, and says what they do. Nobody says what becomes of them.
#[test]
fn the_agents_it_starts_are_told_as_one() {
    let mut talk = open();
    talk.command(prompt("hello"));
    let from = session(PROGRAM, &["--uid="]);
    let updated = Session { edition: Some("another".into()), ..from.clone() };
    assert!(!talk.adapt(&from, &updated), "its program changed");
    let started = |events: &[Event]| {
        let [Event::Tool(tool)] = events else { panic!("{events:?}") };
        tool.native_agents.clone().map(|all| all.into_iter().map(|one| (one.status, one.task, one.result)).collect())
    };
    let call = |id: &str, title: &str, status: &str| json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": title, "status": status, "rawOutput": "Two readers" });
    let text = || Some(String::from("Two readers"));
    let running = Some(vec![(NativeStatus::Running, text(), None)]);
    assert_eq!(started(&talk.says(call("a", "Running invoke_subagent", "completed"))), running);
    assert!(talk.adapt(&from, &updated), "what it started would go with it");
    let failed = Some(vec![(NativeStatus::Error, None, text())]);
    assert_eq!(started(&talk.says(call("b", "Running start_subagent", "failed"))), failed);
    let mut other = call("c", "Running invoke_subagent", "completed");
    other["_meta"] = json!({ "is_mcp_tool_call": true });
    assert_eq!(started(&talk.says(other)), None, "a tool of a server of the person");
}

/// An answer to what they reported may start one more, whose launch nobody closes either.
#[test]
fn an_agent_started_after_the_prompt_does_not_hold_the_turn_by_itself() {
    let mut talk = open();
    let call = |id: &str| json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "Running start_subagent" });
    talk.says(call("a"));
    let end = json!({ "id": talk.last, "result": { "stopReason": "end_turn" } }).to_string();
    talk.bare(|codec, out| codec.line(&end, out));
    let none_works = || Seen::Children { launched: 1, at_work: Default::default(), owes_answer: false };
    talk.sees(none_works());
    talk.says(call("b"));
    let mut events = vec![];
    for _ in 0..8 {
        talk.bare(|codec, out| codec.woken(out));
        events.extend(talk.sees(none_works()).events);
    }
    assert_eq!(events, [Event::Done(Outcome::Done)]);
}

/// Those that reported before are not among them. What cannot be read says nothing against what was read.
#[test]
fn the_agents_that_end_with_its_process_are_told() {
    let children = |names: &[&str]| Seen::Children {
        launched: 2,
        at_work: names.iter().map(ToString::to_string).collect(),
        owes_answer: false,
    };
    let running = || {
        let mut talk = open();
        let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "title": "Running invoke_subagent" });
        talk.says(call);
        talk
    };
    let mut talk = running();
    assert_eq!(talk.codec.lost(), [] as [&str; 0]);
    talk.bare(|codec, out| codec.dies("", out));
    assert_eq!(talk.codec.looks(), Some(Look::Children { conversation: "s".into(), calls: vec!["a".into()] }));
    talk.sees(children(&["Reader (2)"]));
    assert_eq!((talk.codec.lost(), talk.codec.looks()), (vec!["Reader (2)".to_string()], None));

    let mut talk = running();
    let end = json!({ "id": talk.last, "result": { "stopReason": "end_turn" } }).to_string();
    talk.bare(|codec, out| codec.line(&end, out));
    talk.sees(children(&["Writer (1)", "Reader (2)"]));
    assert_eq!(talk.codec.lost(), ["Reader (2)", "Writer (1)"]);
    talk.bare(|codec, out| codec.dies("", out));
    talk.sees(Seen::Nothing);
    assert_eq!(talk.codec.lost(), ["Reader (2)", "Writer (1)"]);
}
