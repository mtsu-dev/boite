mod launch;

use super::*;
use crate::{
    About, Attachment, Background, Reply,
    command::{BY_SCRIPT, LATER},
};
use api::{
    messages::{ToolStatus, Trigger},
    questions::QuestionAnswer,
    threads::{BackgroundKind, BackgroundState, Breakdown, PermissionMode},
};

/// A conversation with a dsh that this test plays. It goes through a save before each line, as after a restart.
struct Talk {
    dsh: Dsh,
    /// What was asked of it and has no answer yet.
    asked: Vec<Value>,
    /// What it was answered.
    answered: Vec<Value>,
}

/// What came of it, and the names of what dsh was asked then.
type Said = (Vec<Event>, Vec<String>);

fn session() -> Session {
    Session {
        program: "dsh".into(),
        cwd: "/project".into(),
        home: Some("/home/of/dsh".into()),
        additions: "/scratch".into(),
        relay: Some("http://127.0.0.1:1/dsh/x/v1".into()),
        ..Session::default()
    }
}

fn prompt(text: &str) -> Command {
    Command::Prompt(Prompt { text: text.into(), ..Prompt::default() })
}

fn part(event: &Event) -> &Part {
    let Event::Part(part) = event else { panic!("{event:?}") };
    &part.0
}

fn chosen(id: &str) -> Reply {
    Reply::Answered(QuestionAnswer { option_ids: vec![id.into()], ..QuestionAnswer::default() })
}

impl Talk {
    fn new(session: &Session) -> Self {
        let mut out = Out::default();
        let mut talk = Self { dsh: Dsh::open(session, &mut out), asked: vec![], answered: vec![] };
        talk.said(out);
        talk
    }

    fn open(session: &Session) -> Self {
        let mut talk = Self::new(session);
        talk.does("initialize", json!({ "serverInfo": { "name": SERVER } }));
        talk
    }

    /// In a turn that began, in a conversation of this name.
    fn running(session: &Session) -> (Self, String) {
        let mut talk = Self::open(session);
        assert_eq!(talk.tell(prompt("go")).0, [Event::phase(Phase::Waiting)]);
        let id = talk.asked("session/prompt")["sessionId"].as_str().unwrap().to_string();
        talk.does("session/prompt", json!({ "messageId": "m" }));
        (talk, id)
    }

    fn said(&mut self, out: Out) -> Said {
        let mut names = vec![];
        for line in out.stdin.lines() {
            let told: Value = serde_json::from_str(line).unwrap();
            match told["method"].as_str() {
                Some(method) => {
                    names.push(method.into());
                    self.asked.push(told);
                }
                None => self.answered.push(told),
            }
        }
        (out.events, names)
    }

    fn tell(&mut self, command: Command) -> Said {
        let mut out = Out::default();
        self.dsh.command(command, &mut out);
        self.said(out)
    }

    fn hear(&mut self, told: Value) -> Said {
        self.dsh = serde_json::from_str(self.dsh.save().get()).unwrap();
        let mut out = Out::default();
        self.dsh.line(&told.to_string(), &mut out);
        self.said(out)
    }

    /// What it was last asked by this name.
    fn asked(&self, method: &str) -> Value {
        self.asked.iter().rfind(|asked| asked["method"] == method).unwrap()["params"].clone()
    }

    fn answer(&mut self, method: &str, mut answer: Value) -> Said {
        let at = self.asked.iter().position(|asked| asked["method"] == method).unwrap();
        answer["id"] = self.asked.remove(at)["id"].clone();
        self.hear(answer)
    }

    fn does(&mut self, method: &str, result: Value) -> Said {
        self.answer(method, json!({ "result": result }))
    }

    fn refuses(&mut self, method: &str, message: &str) -> Said {
        self.answer(method, json!({ "error": { "code": -1, "message": message } }))
    }

    fn event(&mut self, id: &str, kind: &str, data: Value) -> Vec<Event> {
        let params = json!({ "sessionId": id, "event": { "type": kind, "data": data } });
        self.hear(json!({ "method": "session.event", "params": params })).0
    }

    fn completes(&mut self, id: &str) {
        assert_eq!(self.event(id, "turn/end", json!({ "reason": { "kind": "completed" } })), []);
    }
}

#[test]
fn dsh_is_waited_for_until_it_takes_the_prompt() {
    let mut talk = Talk::new(&session());
    let waited = |talk: &Talk| talk.dsh.unanswered().map(|(step, limit)| (step, limit.as_secs()));
    assert_eq!(waited(&talk), Some(("dsh did not answer initialize".into(), 90)));
    talk.does("initialize", json!({ "serverInfo": { "name": SERVER } }));
    assert_eq!(waited(&talk), None, "at rest");
    talk.tell(prompt("go"));
    assert_eq!(waited(&talk), Some(("dsh did not answer session/prompt".into(), 30)));
    talk.does("session/prompt", json!({ "messageId": "m" }));
    assert_eq!(waited(&talk), None, "a turn takes its time");
}

#[test]
fn a_turn_tells_what_it_does_and_where_to_go_on_from() {
    let mut talk = Talk::new(&session());
    let hello = talk.asked("initialize");
    assert_eq!((&hello["model"], &hello["reasoningEffort"]), (&json!(ROUTE), &json!("max")));
    assert_eq!(talk.tell(prompt("go")).1, [""; 0]);
    let image = Attachment::Image { mime_type: "image/png".into(), path: "/a".into(), data: "YWJj".into(), name: None };
    talk.tell(Command::Interrupt);
    talk.tell(Command::Prompt(Prompt { text: "look".into(), attachments: vec![image], ..Prompt::default() }));
    assert_eq!(talk.does("initialize", json!({ "serverInfo": { "name": SERVER } })).1, ["session/prompt"]);
    let asked = talk.asked("session/prompt");
    let blocks =
        json!([{ "type": "image", "data": "YWJj", "mimeType": "image/png" }, { "type": "text", "text": "look" }]);
    assert_eq!(asked["contentBlocks"], blocks);
    let id = asked["sessionId"].as_str().unwrap().to_string();
    let (events, orders) = talk.does("session/prompt", json!({ "messageId": "m" }));
    assert_eq!(
        (events, orders),
        (vec![Event::Session { id: id.clone(), resume_at: None }], vec!["session/wait".into()])
    );

    let delta = json!({ "sessionId": id, "type": "text-delta", "text": "hi" });
    assert_eq!(talk.hear(json!({ "method": "boite.delta", "params": delta })).0, [Event::Text("hi".into())]);
    let events =
        talk.event(&id, "tool/call", json!({ "name": "read", "callId": "1", "arguments": "{\"path\":\"a\"}" }));
    let Event::Tool(call) = &events[0] else { panic!("{events:?}") };
    assert_eq!((&*call.name, &call.input, &call.summary), ("read", &json!({ "path": "a" }), &None));
    let result = json!({ "message": { "toolCallId": "1", "isError": true, "content": [{ "text": "no" }] } });
    let events = talk.event(&id, "tool/result", result);
    let Event::Tool(call) = &events[0] else { panic!("{events:?}") };
    assert_eq!((call.status, call.output.as_deref()), (ToolStatus::Error, Some("no")));
    let used = json!({ "usage": { "inputTokens": 41, "cacheReadTokens": 12, "outputTokens": 7 } });
    talk.event(&id, "assistant/message", used.clone());
    let events = talk.event(&id, "assistant/message", used);
    let Event::Usage(used) = &events[0] else { panic!("{events:?}") };
    assert_eq!((used.input_tokens, used.cache_read_tokens), (82, 24));
    let breakdown = Some(Breakdown { input: 41, cache: 12, output: 7 });
    assert_eq!(events[1], Event::Context { tokens: 60, window: Some(WINDOW), breakdown });
    talk.completes(&id);
    let (events, _) = talk.does("session/wait", json!({ "entry": "15", "tokens": 60 }));
    let there = Event::Session { id, resume_at: Some("15".into()) };
    assert_eq!(
        events,
        [Event::Context { tokens: 60, window: Some(WINDOW), breakdown: None }, there, Event::Done(Outcome::Done)]
    );
}

#[test]
fn what_it_says_of_a_turn_shows_that_it_goes_on() {
    let (mut talk, id) = Talk::running(&session());
    assert!(!talk.dsh.is_heard());
    assert_eq!(talk.event(&id, "nothing/known", json!({})), []);
    assert_eq!((talk.dsh.is_heard(), talk.dsh.is_heard()), (true, false));
    talk.event("another", "nothing/known", json!({}));
    assert!(!talk.dsh.is_heard());
}

#[test]
fn a_conversation_goes_on_from_a_copy_or_is_gone() {
    let there = Session { resume: Some("old".into()), resume_at: Some("7".into()), ..session() };
    let mut talk = Talk::open(&there);
    let copy = talk.asked("boite/fork");
    assert_eq!((&copy["sessionId"], &copy["at"]), (&json!("old"), &json!(7)));
    assert_eq!(talk.does("boite/fork", json!({})).1, ["session/resume"]);
    let asked = talk.asked("session/resume");
    assert_eq!((&asked["sessionId"], &asked["permissionMode"]), (&copy["into"], &json!("read-only")));
    let named = Event::Session { id: copy["into"].as_str().unwrap().into(), resume_at: None };
    assert_eq!(talk.does("session/resume", json!({})).0, [named]);

    let mut talk = Talk::open(&Session { resume: Some("old".into()), ..session() });
    talk.tell(prompt("go"));
    let (events, orders) = talk.does("session/resume", json!({ "missing": true }));
    let message = "dsh session no longer exists".into();
    assert_eq!(events, [Event::Done(Outcome::Failed { why: Failure::Lost, message })]);
    assert!(orders.is_empty() && talk.dsh.is_spent());
}

#[test]
fn what_is_added_is_answered_before_the_turn_ends() {
    let (mut talk, id) = Talk::running(&session());
    let added = |added| Command::Steer(Prompt { text: "more".into(), added: Some(added), ..Prompt::default() });
    assert_eq!(talk.tell(added(1)).1, ["boite/steer"]);
    talk.does("boite/steer", json!({ "accepted": true }));
    talk.tell(added(2));
    assert!(talk.dsh.steers());
    talk.completes(&id);
    assert!(!talk.dsh.steers(), "the turn is over");
    // It is over for dsh, which still has to say so of what came last.
    assert_eq!(talk.does("session/wait", json!({ "entry": "3" })).0, []);
    let (events, _) = talk.does("boite/steer", json!({ "accepted": false }));
    assert_eq!((&events[0], events.last()), (&Event::Untold(2), Some(&Event::Done(Outcome::Done))));
}

#[test]
fn a_turn_stops_or_says_why_it_fails() {
    let (mut talk, id) = Talk::running(&session());
    assert_eq!((talk.tell(Command::Interrupt).1, talk.dsh.steers()), (vec!["boite/stop".into()], false));
    talk.event(&id, "turn/end", json!({ "reason": { "kind": "cancelled" } }));
    assert_eq!(talk.does("session/wait", json!({})).0, [Event::Done(Outcome::Stopped)]);
    assert!(!talk.dsh.is_spent());

    talk.tell(prompt("again"));
    talk.does("session/prompt", json!({ "messageId": "m" }));
    talk.event(&id, "turn/end", json!({ "reason": { "kind": "error", "error": { "message": "no credit" } } }));
    let failed = |message: &str| Event::Done(Outcome::Failed { why: Failure::Other, message: message.into() });
    assert_eq!(talk.does("session/wait", json!({ "entry": "9" })).0, [failed("no credit")]);

    talk.tell(prompt("again"));
    assert_eq!(talk.refuses("session/prompt", "busy").0, [failed("dsh session/prompt: busy")]);
    assert!(talk.dsh.is_spent());

    // One that is told to stop before dsh takes its prompt.
    let mut talk = Talk::open(&session());
    talk.tell(prompt("go"));
    assert_eq!(talk.tell(Command::Interrupt), (vec![], vec![]));
    assert_eq!(talk.does("session/prompt", json!({ "messageId": "m" })).1, ["session/wait", "boite/stop"]);

    let mut talk = Talk::new(&session());
    let (events, _) = talk.does("initialize", json!({ "serverInfo": { "name": "other" } }));
    assert_eq!(events, [failed("Expected the dsh SDK runtime")]);
}

#[test]
fn it_asks_before_a_call_and_one_question_after_another() {
    let (mut talk, id) = Talk::running(&session());
    talk.event(&id, "tool/call", json!({ "name": "bash", "callId": "1", "arguments": "{\"command\":\"ls\"}" }));
    let asks = json!({ "sessionId": id, "toolName": "bash", "callId": "1", "reason": "writes" });
    let (events, _) = talk.hear(json!({ "id": "a", "method": "approval/request", "params": asks }));
    let Event::Ask(asked) = &events[0] else { panic!("{events:?}") };
    let about = About::Permission {
        tool: "bash".into(),
        input: json!({ "command": "ls" }),
        description: Some("writes".into()),
        path: None,
    };
    assert_eq!(asked.about, about);
    talk.tell(Command::Answer { ask: asked.id.clone(), reply: Reply::Allow { always: false } });
    assert_eq!(talk.answered.pop().unwrap()["result"], json!({ "outcome": "allowed-once" }));

    let questions = json!([
        { "id": "q1", "header": "Pick", "question": "Which?", "options": [{ "label": "A", "description": "" }, { "label": "B" }] },
        { "id": "q2", "question": "Sure?", "intent": { "kind": "approval" }, "options": [{ "label": "Yes" }], "multiSelect": true },
    ]);
    let asks = json!({ "sessionId": id, "requestId": "r", "questions": questions });
    let (events, _) = talk.hear(json!({ "id": 5, "method": "user-question/ask", "params": asks }));
    let Event::Ask(asked) = &events[0] else { panic!("{events:?}") };
    let About::Question { text, options, allow_text: true, multiple: false, waits: false } = &asked.about else {
        panic!("{asked:?}")
    };
    assert_eq!((&**text, &*options[1].id, &options[0].description), ("Pick\nWhich?", "B", &None));
    let (events, _) = talk.tell(Command::Answer { ask: asked.id.clone(), reply: chosen("B") });
    let Event::Ask(asked) = &events[0] else { panic!("{events:?}") };
    let About::Question { allow_text: false, multiple: true, waits: true, .. } = &asked.about else {
        panic!("{asked:?}")
    };
    talk.tell(Command::Answer { ask: asked.id.clone(), reply: chosen("Yes") });
    let answers = json!([{ "id": "q1", "selected": ["B"] }, { "id": "q2", "selected": ["Yes"] }]);
    assert_eq!(talk.answered.pop().unwrap(), json!({ "jsonrpc": "2.0", "id": 5, "result": { "answers": answers } }));

    // It gives up by itself, and so does the turn.
    let asks = json!({ "sessionId": id, "requestId": "r", "questions": [{ "id": "q", "question": "More?" }] });
    let mut ask = |id: u64| talk.hear(json!({ "id": id, "method": "user-question/ask", "params": asks })).0.remove(0);
    let Event::Ask(asked) = ask(6) else { panic!("a card") };
    let given_up = json!({ "method": "user-question.cancelled", "params": { "sessionId": id, "requestId": "r" } });
    assert_eq!(talk.hear(given_up).0, [Event::Withdraw(asked.id)]);
    let mut ask = |id: u64| talk.hear(json!({ "id": id, "method": "user-question/ask", "params": asks })).0.remove(0);
    let Event::Ask(asked) = ask(7) else { panic!("a card") };
    assert_eq!(talk.tell(Command::Interrupt).0, [Event::Withdraw(asked.id)]);
    assert_eq!(talk.answered.pop().unwrap()["result"], json!({ "cancelled": true }));
}

#[test]
fn a_question_of_its_model_is_answered_at_once() {
    let (mut talk, id) = Talk::running(&session());
    let review = json!({ "id": "p", "question": "Go?", "intent": { "kind": "plan-review" } });
    let questions = json!([{ "id": "a", "question": "A?" }, { "id": "b", "question": "B?" }, review]);
    let asks = json!({ "sessionId": id, "requestId": "r", "questions": questions });
    let (mut events, _) = talk.hear(json!({ "id": 5, "method": "user-question/ask", "params": asks }));
    let mut waited = vec![];
    for reply in [Reply::Later, Reply::Later, chosen("Go")] {
        let Event::Ask(asked) = &events[0] else { panic!("{events:?}") };
        let About::Question { waits, .. } = &asked.about else { panic!("{asked:?}") };
        waited.push(*waits);
        events = talk.tell(Command::Answer { ask: asked.id.clone(), reply }).0;
    }
    assert_eq!(waited, [false, false, true], "a plan waits for its approval");
    let later = |id: &str| json!({ "id": id, "selected": [], "custom": LATER });
    let answers = json!([later("a"), later("b"), { "id": "p", "selected": ["Go"] }]);
    assert_eq!(talk.answered.pop().unwrap()["result"], json!({ "answers": answers }));
}

/// dsh reads any word beside a choice as a refusal, where it asks for an approval itself.
#[test]
fn a_script_can_approve_what_dsh_asks() {
    for kind in [json!({ "kind": "approval" }), json!({ "kind": "plan-review" }), Value::Null] {
        for text in [None, Some("Shorter")] {
            let (mut talk, id) = Talk::running(&session());
            let asks = json!({ "sessionId": id, "requestId": "r", "questions": [{ "id": "p", "question": "Go?", "intent": kind }] });
            let (events, _) = talk.hear(json!({ "id": 5, "method": "user-question/ask", "params": asks }));
            let Event::Ask(asked) = &events[0] else { panic!("{events:?}") };
            let answer = QuestionAnswer {
                option_ids: vec!["Go".into()],
                text: text.map(Into::into),
                by_script: Some(true),
                ..QuestionAnswer::default()
            };
            talk.tell(Command::Answer { ask: asked.id.clone(), reply: Reply::Answered(answer) });
            let said = talk.answered.pop().unwrap()["result"]["answers"][0]["custom"].clone();
            let expected = match text {
                Some(text) => json!(format!("{BY_SCRIPT}\n{text}")),
                None if kind.is_null() => json!(BY_SCRIPT),
                None => Value::Null,
            };
            assert_eq!(said, expected, "{kind} {text:?}");
        }
    }
}

#[test]
fn nobody_is_asked_where_the_person_said_so() {
    let (mut talk, id) = Talk::running(&Session { permission_mode: PermissionMode::DontAsk, ..session() });
    let asks = json!({ "sessionId": id, "toolName": "bash", "callId": "1" });
    assert_eq!(talk.hear(json!({ "id": 1, "method": "approval/request", "params": asks })).0, []);
    assert_eq!(talk.answered.pop().unwrap()["result"], json!({ "outcome": "rejected" }));
    // Another conversation is not this one's to answer for.
    let asks = json!({ "sessionId": "other", "toolName": "bash", "callId": "1" });
    talk.hear(json!({ "id": 2, "method": "approval/request", "params": asks }));
    assert_eq!(talk.answered.pop().unwrap()["result"], json!({ "outcome": "cancelled" }));
}

#[test]
fn a_conversation_is_summed_up_when_asked() {
    let (mut talk, id) = Talk::running(&session());
    let cut = json!({ "sessionId": id, "before": 900, "after": 90, "background": true });
    let (events, _) = talk.hear(json!({ "method": "boite.compacted", "params": cut }));
    let Part::Compaction { trigger: Trigger::Auto, pre_tokens: Some(900), background: Some(true), .. } =
        part(&events[0])
    else {
        panic!("{events:?}")
    };
    assert_eq!(events[1], Event::Context { tokens: 90, window: Some(WINDOW), breakdown: None });
    talk.completes(&id);
    talk.does("session/wait", json!({ "entry": "1" }));

    assert_eq!(talk.tell(Command::Compact).1, ["session/query"]);
    assert_eq!(talk.asked("session/query")["contentBlocks"][0]["text"], "/compact");
    assert!(!talk.dsh.hears());
    let result = json!({ "execution": { "result": { "kind": "success", "text": "Nothing to do" } } });
    let (events, orders) = talk.does("session/query", result);
    let Part::Notice { detail, .. } = part(&events[0]) else { panic!("{events:?}") };
    assert_eq!((&**detail, orders), ("Nothing to do", vec!["session/wait".to_string()]));
    let (events, _) = talk.does("session/wait", json!({ "entry": "2" }));
    assert_eq!(events.last(), Some(&Event::Done(Outcome::Done)));

    talk.tell(Command::Compact);
    let result = json!({ "execution": { "result": { "kind": "error", "text": "no model" } } });
    assert_eq!(talk.does("session/query", result), (vec![], vec!["session/wait".to_string()]));
    let (events, _) = talk.does("session/wait", json!({ "entry": "2" }));
    let failed = Event::Done(Outcome::Failed { why: Failure::Other, message: "no model".into() });
    assert_eq!(events.last(), Some(&failed));
    assert!(!talk.dsh.is_spent());
}

#[test]
fn what_ends_during_a_summary_begins_a_turn_that_can_ask_and_be_stopped() {
    let (mut talk, id) = Talk::running(&session());
    talk.completes(&id);
    talk.does("session/wait", json!({ "entry": "1" }));
    let result = json!({ "execution": { "result": { "kind": "success", "text": "Shorter" } } });
    // dsh begins it before it answers the command, or after.
    for is_before in [true, false] {
        talk.tell(Command::Compact);
        if is_before {
            assert_eq!(talk.event(&id, "turn/start", Value::Null), []);
        }
        talk.does("session/query", result.clone());
        if !is_before {
            assert_eq!(talk.event(&id, "turn/start", Value::Null), []);
        }
        assert!(talk.dsh.hears() && talk.dsh.steers());
        let ask = json!({ "sessionId": id, "callId": "call-1", "toolName": "bash" });
        let (events, _) = talk.hear(json!({ "id": 71, "method": "approval/request", "params": ask }));
        assert!(matches!(events[..], [Event::Ask(_), ..]), "{events:?}");
        assert_eq!(talk.tell(Command::Interrupt).1, ["boite/stop"]);
        let (events, _) = talk.does("session/wait", json!({ "entry": "3" }));
        assert_eq!(events.last(), Some(&Event::Done(Outcome::Stopped)));
    }
}

#[test]
fn what_it_left_running_is_told_and_it_goes_on_once_that_ends() {
    let (mut talk, id) = Talk::running(&session());
    let jobs = |talk: &mut Talk, id: &str, jobs: Value| {
        talk.hear(json!({ "method": "boite.jobs", "params": { "sessionId": id, "jobs": jobs } })).0
    };
    for shell in ["pwsh", "bash"] {
        let build = json!([{ "id": "bash-1", "kind": shell, "description": "Build it" }]);
        let (kind, description) = (BackgroundKind::Shell, "Build it".into());
        let left = Background { id: "bash-1".into(), kind, description, tool_id: None };
        assert_eq!(jobs(&mut talk, &id, build), [Event::Background(vec![left])]);
    }
    assert_eq!(jobs(&mut talk, "another", json!([])), []);
    talk.completes(&id);
    let waited = json!({ "entry": "12", "tokens": 60 });
    assert_eq!(talk.does("session/wait", waited.clone()).0.last(), Some(&Event::Done(Outcome::Done)));

    // Nobody asked for anything since.
    let over = json!({ "sessionId": id, "id": "bash-1", "status": "failed" });
    let ended = Event::Over { id: "bash-1".into(), state: BackgroundState::Error };
    assert_eq!(talk.hear(json!({ "method": "boite.over", "params": over })).0, [ended]);
    assert_eq!(jobs(&mut talk, &id, json!([])), [Event::Background(vec![])]);
    let params = json!({ "sessionId": id, "event": { "type": "turn/start" } });
    let begins = Event::Begin { text: "Background work finished".into(), label: None, is_wake: false };
    let (told, asked) = talk.hear(json!({ "method": "session.event", "params": params }));
    assert_eq!((told, asked), (vec![begins], vec!["session/wait".to_string()]));
    talk.completes(&id);
    assert_eq!(talk.does("session/wait", waited.clone()).0.last(), Some(&Event::Done(Outcome::Done)));
    // One that a person asked for begins no other.
    talk.tell(prompt("and now?"));
    talk.does("session/prompt", json!({ "messageId": "m" }));
    assert_eq!(talk.event(&id, "turn/start", Value::Null), []);
    // Cut short, it goes on as something else ends: how it ends then is what counts.
    talk.event(&id, "turn/end", json!({ "reason": { "kind": "max-tokens" } }));
    talk.event(&id, "turn/start", Value::Null);
    talk.completes(&id);
    assert_eq!(talk.does("session/wait", waited).0.last(), Some(&Event::Done(Outcome::Done)));
}

#[test]
fn only_the_effort_changes_as_it_runs() {
    let from = session();
    let to = Session { effort: Some("low".into()), ..session() };
    let mut out = Out::default();
    assert!(!Talk::open(&from).dsh.adapt(&from, &to, &mut out));
    let (mut talk, id) = Talk::running(&from);
    assert!(talk.dsh.adapt(&from, &to, &mut out));
    let told: Value = serde_json::from_str(&out.stdin).unwrap();
    let selection = json!({ "provider": "douane", "model": ROUTE, "reasoningEffort": "low" });
    assert_eq!(
        (&told["method"], &told["params"]),
        (&json!("boite/effort"), &json!({ "sessionId": id, "selection": selection }))
    );
    assert!(!talk.dsh.adapt(&to, &Session { permission_mode: PermissionMode::Yolo, ..to.clone() }, &mut out));
}

#[test]
fn hooks_are_told_by_what_came_of_them() {
    let (mut talk, id) = Talk::running(&session());
    let mut outcome = |told: Value| {
        let mut data = json!({ "point": "PreToolUse", "handlerId": "h", "exitCode": 0 });
        data.as_object_mut().unwrap().extend(told.as_object().unwrap().clone());
        let events = talk.event(&id, "hook/result", data);
        let [Event::Hook(ran)] = &events[..] else { panic!("{events:?}") };
        (ran.outcome, ran.message.clone())
    };
    use api::hooks::Outcome::{Blocked, Failed, Ok, Stopped};
    assert_eq!(outcome(json!({ "stderrSummary": "" })), (Ok, None));
    assert_eq!(outcome(json!({ "exitCode": 1, "stderrSummary": "x" })), (Failed, Some("x".into())));
    assert_eq!(outcome(json!({ "decision": "deny", "exitCode": 2 })), (Blocked, None));
    assert_eq!(outcome(json!({ "decision": "stop" })), (Stopped, None));
}
