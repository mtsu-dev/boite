//! What an agent asks a person: with the tool of its harness, which does not hold the turn, or with `boite ask --wait`,
//! which does.

use crate::{
    commands::boite,
    core::{Core, Folder, commands, soon, words},
    talk::said,
    team::{alone, spawn},
};
use api::{
    ThreadId,
    messages::Role,
    questions::{self, Asked, Question, WaitState},
    talk, team,
    threads::{Thread, ThreadStatus},
    turns::{Finished, TurnStatus},
};
use serde_json::{Value, json};

async fn open(folder: &Folder) -> (Core, Thread) {
    let core = Core::start(folder).await;
    let thread = core.thread(folder).await;
    (core, thread)
}

async fn asked(core: &mut Core) -> Question {
    core.hear::<Asked>(|_| true).await.0
}

/// The person chooses the first option, or says so.
async fn answer(core: &Core, asked: &Question) {
    let given = match asked.options.first() {
        Some(option) => json!({ "optionIds": [option.id] }),
        None => json!({ "optionIds": [], "text": "Round" }),
    };
    let mut params = json!({ "threadId": asked.thread_id, "questionId": asked.id });
    params.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
    core.ask::<questions::Answer>(params).await;
}

/// The messages that quote a question back to the agent.
async fn told(core: &Core, thread: &Thread) -> Vec<String> {
    let messages = core.messages(thread.id).await;
    let prompts =
        messages.iter().filter(|message| message.head.role == Role::User).map(|message| words(&message.parts));
    prompts.filter(|text| text.starts_with("> ")).collect()
}

#[tokio::test]
async fn a_question_of_a_model_does_not_hold_its_turn() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    // It is told at once that nobody answered yet, and ends its turn with the card open.
    let turn = core.prompt(thread.id, "/wonder Which shape?\nand on I go").await;
    let question = asked(&mut core).await;
    assert_eq!((&*question.text, question.r#async), ("Which shape?", Some(true)));
    assert_eq!(core.done(turn.id).await.status, TurnStatus::Done);
    let said = core.last_words(thread.id).await;
    assert!(said.contains("has not answered yet") && said.contains("and on I go"), "{said}");
    assert_ne!(core.row(thread.id).await.status, ThreadStatus::Waiting);
    let list = core.ask::<questions::List>(json!({ "threadId": thread.id })).await;
    assert_eq!(list.len(), 1, "the card outlives the turn");

    answer(&core, &question).await;
    core.hear::<Finished>(|next| next.0.id != turn.id).await;
    assert_eq!(told(&core, &thread).await, ["> Which shape?\n\nRound"]);

    // In a turn that still runs, the answer comes to that turn.
    let turn = core.prompt(thread.id, "/wonder Which size?\n/hear\ndone").await;
    let question = asked(&mut core).await;
    answer(&core, &question).await;
    core.done(turn.id).await;
    let said = told(&core, &thread).await;
    assert_eq!(said.last().unwrap(), "> Which size?\n\nRound");
    assert!(core.last_words(thread.id).await.contains("> Which size?"), "the same turn heard it");
    core.stop().await;
}

#[tokio::test]
async fn a_question_holds_the_turn_where_the_person_said_so() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    core.set(json!({ "asyncQuestions": false })).await;
    let turn = core.prompt(thread.id, "/wonder Which shape?").await;
    let question = asked(&mut core).await;
    assert_eq!(question.r#async, None);
    assert_eq!(core.row(thread.id).await.status, ThreadStatus::Waiting);
    answer(&core, &question).await;
    core.done(turn.id).await;
    assert_eq!(core.last_words(thread.id).await.trim(), "Round");
    assert!(told(&core, &thread).await.is_empty());
    core.stop().await;
}

/// Its card closes with its turn, so it could not have the answer later.
#[tokio::test]
async fn a_question_holds_the_turn_of_a_subagent() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let thread = core.thread(&folder).await;
    let child = spawn(&core, thread.id, "/wonder Which shape?").await;
    let question = asked(&mut core).await;
    assert_eq!((question.thread_id, question.r#async), (child, None));
    assert_eq!(core.row(child).await.status, ThreadStatus::Waiting);
    answer(&core, &question).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    assert_eq!(core.last_words(child).await.trim(), "Round");
    core.stop().await;
}

/// Its first answer is all that the agent that started it hears of it.
#[tokio::test]
async fn a_question_holds_the_first_turn_of_a_conversation_that_an_agent_started() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let from = core.thread(&folder).await.id;
    let told = said(&mut core, from, &commands(["thread new project /wonder Which shape --title Helper"])).await;
    let made: ThreadId = told.lines().find_map(|line| line.strip_prefix("thread: ")).unwrap().parse().unwrap();
    // Nobody opened that conversation, so its question is told to no client here.
    let open = async || core.ask::<questions::List>(json!({ "threadId": made })).await;
    soon("it asks", async || !open().await.is_empty()).await;
    let question = open().await.remove(0);
    assert_eq!((question.r#async, core.row(made).await.status), (None, ThreadStatus::Waiting));
    let letters = async |core: &Core| core.ask::<talk::Get>(json!({ "threadId": from })).await.messages;
    assert!(letters(&core).await.is_empty(), "nothing is told before the person answers");
    answer(&core, &question).await;
    core.hear::<Finished>(|event| event.0.thread_id == from).await;
    let heard = letters(&core).await;
    assert!(heard.len() == 1 && heard[0].letter.text.contains("Round"), "one letter, with the answer");
    core.stop().await;
}

/// The words of its parent answer it, and need not be one of its options.
#[tokio::test]
async fn a_parent_answers_a_command_that_waits() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, &commands(["ask Which? Red Blue --wait"])).await;
    let question = asked(&mut core).await;
    assert_eq!((question.r#async, question.pressing), (Some(true), Some(true)));
    let green = json!({ "threadId": parent, "toThreadId": child, "text": "Dark green", "requestId": "green" });
    core.ask::<team::Send>(green).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    let said: String = core.messages(child).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains("answer: Dark green"), "{said}");
    core.stop().await;
}

#[tokio::test]
async fn a_command_that_waits_has_the_answer_and_no_message_repeats_it() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let turn = core.prompt(thread.id, &commands(["ask Which? Red Blue --wait"])).await;
    let question = asked(&mut core).await;
    answer(&core, &question).await;
    core.done(turn.id).await;
    let said: String = core.messages(thread.id).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains(&format!("asked: {}\nanswer: Red\n", question.id)), "{said}");
    assert_eq!(told(&core, &thread).await, [""; 0]);
    assert_eq!(core.open(thread.id).await["turns"].as_array().unwrap().len(), 1, "nothing comes after");

    // One that is closed ends the wait too.
    let turn = core.prompt(thread.id, &commands(["ask Which? Red Blue --wait"])).await;
    let question = asked(&mut core).await;
    core.ask::<questions::Skip>(json!({ "threadId": thread.id, "questionId": question.id })).await;
    core.done(turn.id).await;
    let said: String = core.messages(thread.id).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains("closed without an answer"), "{said}");
    core.stop().await;
}

#[tokio::test]
async fn an_answer_after_the_wait_is_a_message() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let turn = core.prompt(thread.id, &commands(["ask Which? Red Blue --wait --timeout 0"])).await;
    let question = asked(&mut core).await;
    core.done(turn.id).await;
    let said: String = core.messages(thread.id).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains("no answer within 0s; it will arrive later as a message"), "{said}");
    answer(&core, &question).await;
    core.hear::<Finished>(|next| next.0.id != turn.id).await;
    assert_eq!(told(&core, &thread).await, ["> Which?\n\nRed"]);
    core.stop().await;
}

/// A command can outlive its turn: what it prints then is read by nobody.
#[tokio::test]
async fn an_answer_is_a_message_once_the_turn_is_over() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    core.turn(thread.id, "hello").await;
    let (command, _events) = core.another().await;
    let asks = json!({ "threadId": thread.id, "text": "Which?", "options": ["Red"], "timeoutMs": 2000 });
    let asks: questions::AskAndWaitParams = serde_json::from_value(asks).unwrap();
    let (waited, ()) = tokio::join!(command.call::<questions::AskAndWait>(&asks), async {
        let question = asked(&mut core).await;
        answer(&core, &question).await;
        core.hear::<Finished>(|_| true).await;
    });
    assert_eq!(waited.unwrap().state, WaitState::Waiting);
    assert_eq!(told(&core, &thread).await, ["> Which?\n\nRed"]);
    core.stop().await;
}

/// A wait that is refused leaves no card behind.
#[tokio::test]
async fn a_wait_that_cannot_be_asks_nothing() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let lines = ["ask Which? --wait --timeout 301", "ask Push? it --decide --not-done nothing --wait"];
    let turn = core.prompt(thread.id, &commands(lines)).await;
    core.done(turn.id).await;
    let said: String = core.messages(thread.id).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains("--timeout: expected 0 to 300 seconds") && said.contains("takes no --wait"), "{said}");
    let list: Value = json!(core.ask::<questions::List>(json!({ "threadId": thread.id })).await);
    assert_eq!(list, json!([]));
    core.stop().await;
}

/// The line breaks of a question are kept from the command to the card, and back to its agent.
#[tokio::test]
async fn a_question_keeps_its_line_breaks() {
    const TEXT: &str = "Which bike?\n\nThere are **2** left:\n1. The red one\n2. The blue one";
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    core.answer(thread.id, "hello").await;
    let id = thread.id.to_string();
    boite(&folder, &["ask", TEXT, "Red", "Blue", "--thread", &id]).unwrap();
    let question = asked(&mut core).await;
    assert_eq!(question.text, TEXT);
    let read = boite(&folder, &["ask", "show", &question.id.to_string(), "--thread", &id]).unwrap();
    assert!(read.contains(TEXT), "{read}");
    answer(&core, &question).await;
    soon("the answer", async || told(&core, &thread).await == [format!("> {TEXT}\n\nRed")]).await;
    core.stop().await;
}

/// How the conversation shows a question: what it says of its end.
async fn shown(core: &Core, asked: &Question) -> Value {
    let messages = json!(core.messages(asked.thread_id).await);
    let parts = messages.as_array().unwrap().iter().flat_map(|message| message["parts"].as_array().unwrap());
    parts.clone().find(|part| part["questionId"] == json!(asked.id)).unwrap().clone()
}

#[tokio::test]
async fn an_agent_takes_its_own_question_back() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let other = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/run boite ask Which? Red Blue").await;
    let question = asked(&mut core).await;
    core.done(turn.id).await;

    // Nobody does it for another conversation.
    let withdraw = format!("/run boite ask withdraw {}", question.id);
    let turn = core.prompt(other.id, &withdraw).await;
    core.done(turn.id).await;
    let said = core.last_words(other.id).await;
    assert!(said.contains(&format!("no question {} waits in this conversation", question.id)), "{said}");
    assert_eq!(core.ask::<questions::List>(json!({ "threadId": thread.id })).await.len(), 1);

    let turn = core.prompt(thread.id, &withdraw).await;
    let closed = core.hear::<questions::Answered>(|_| true).await;
    assert_eq!((closed.question_id, closed.answer.is_none()), (question.id, true), "the card leaves the screens");
    core.done(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(&format!("withdrawn: {}", question.id)), "{said}");
    assert!(core.ask::<questions::List>(json!({ "threadId": thread.id })).await.is_empty());
    let part = shown(&core, &question).await;
    assert_eq!((&part["answer"], &part["withdrawn"]), (&Value::Null, &json!(true)), "{part}");
    assert!(told(&core, &thread).await.is_empty(), "its agent knows");

    // It is gone for good.
    let turn = core.prompt(thread.id, &withdraw).await;
    core.done(turn.id).await;
    assert!(core.last_words(thread.id).await.contains("waits in this conversation"));

    // One that the person closes says nothing of the agent.
    core.prompt(thread.id, "/run boite ask Where? Here").await;
    let question = asked(&mut core).await;
    core.ask::<questions::Skip>(json!({ "threadId": thread.id, "questionId": question.id })).await;
    assert_eq!(shown(&core, &question).await.get("withdrawn"), None);
    core.stop().await;
}

#[tokio::test]
async fn a_card_about_a_setting_is_not_taken_back() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let turn = core.prompt(thread.id, "/run boite settings request toolSummaries true --why Calm").await;
    let question = asked(&mut core).await;
    core.done(turn.id).await;
    let turn = core.prompt(thread.id, &format!("/run boite ask withdraw {}", question.id)).await;
    core.done(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains("is not a card of boite ask"), "{said}");
    assert_eq!(core.ask::<questions::List>(json!({ "threadId": thread.id })).await.len(), 1);
    core.stop().await;
}

/// Its agent is stopped on it, and would wait for ever.
#[tokio::test]
async fn a_question_that_an_agent_waits_for_is_not_taken_back() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let turn = core.prompt(thread.id, "/ask ready?").await;
    let question = asked(&mut core).await;
    let asks = json!({ "threadId": thread.id, "questionId": question.id });
    let refused = core.refused::<questions::Withdraw>(asks).await;
    assert!(refused.message.contains("is not a card of boite ask"), "{}", refused.message);
    assert_eq!(core.ask::<questions::List>(json!({ "threadId": thread.id })).await.len(), 1);
    core.stop_turn(&turn).await;
    core.stop().await;
}

/// `ask status qst_...` was a card called "status" on the screen of a person.
#[tokio::test]
async fn a_mistyped_action_asks_nobody() {
    let folder = Folder::new();
    let (mut core, thread) = open(&folder).await;
    let id = "qst_cbktffy4478twftcmwxg";
    for line in [format!("ask status {id}"), format!("ask cancel {id} --wait"), format!("ask close now {id}")] {
        let turn = core.prompt(thread.id, &format!("/run boite {line}")).await;
        core.done(turn.id).await;
        let said = core.last_words(thread.id).await;
        assert!(said.contains(&format!("boite ask show {id}")), "{line}: {said}");
        assert!(said.contains(&format!("boite ask withdraw {id}")), "{line}: {said}");
    }
    let turn = core.prompt(thread.id, &format!("/run boite ask {id}")).await;
    core.done(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains(&format!("boite ask show {id}")) && said.contains(&format!("withdraw {id}")), "{said}");
    assert!(core.ask::<questions::List>(json!({ "threadId": thread.id })).await.is_empty());

    // One word is a question like any other.
    core.prompt(thread.id, "/run boite ask Ready? Yes No").await;
    assert_eq!(asked(&mut core).await.text, "Ready?");
    core.stop().await;
}
