//! What an agent does with its own conversation, and what those of ordinary conversations say to each other.

mod again;
mod done;
mod family;
mod models;
mod shown;
mod strangers;

use crate::{
    core::{Core, Folder, commands, holds, soon, words},
    team::{alone, spawn},
};
use api::{
    ThreadId, accounts, activity, branches, composer,
    letters::{End, LetterStatus, Origin},
    messages::{Role, Started},
    permissions::Requested,
    projects,
    questions::{self, Asked, Question},
    settings, talk,
    threads::{self, ThreadParams, ThreadStatus},
    turns::{self, Finished, Operation, Turn, TurnStatus},
};
use serde_json::{Value, json};

/// Everything a turn wrote, in all its messages.
pub async fn said(core: &mut Core, thread: ThreadId, prompt: &str) -> String {
    let turn = core.turn(thread, prompt).await;
    said_in(core, &turn).await
}

/// What the agent said in a turn.
async fn said_in(core: &Core, turn: &Turn) -> String {
    let messages = core.messages(turn.thread_id).await;
    let own = messages.iter().filter(|message| message.head.turn_id == turn.id && message.head.role != Role::User);
    own.map(|message| words(&message.parts)).collect::<Vec<_>>().join("\n")
}

/// A conversation as the list has it, without opening it.
async fn row(core: &Core, thread: ThreadId) -> Value {
    json!(core.ask::<threads::Get>(json!({ "threadId": thread })).await)
}

async fn letters(core: &Core, thread: ThreadId) -> Vec<talk::Seen> {
    core.ask::<talk::Get>(json!({ "threadId": thread })).await.messages
}

/// A conversation in a project of its own.
pub async fn stranger(core: &Core, folder: &Folder) -> ThreadId {
    let near = core.thread(folder).await;
    std::fs::create_dir_all(folder.path().join("other")).unwrap();
    let path = folder.path().join("other");
    let project = core.ask::<projects::Add>(json!({ "path": path })).await.id;
    let far = json!({
        "projectId": project, "providerId": "echo", "accountId": near.account_id, "subscribe": true
    });
    core.ask::<threads::Create>(far).await.read().unwrap().id
}

#[tokio::test]
async fn an_agent_finds_the_last_things_that_were_said_of_something() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let [own, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    for prompt in ["First paint", "Then paint it", "Open the door", "At last a lick of paint"] {
        core.turn(other, prompt).await;
    }
    let find = async |core: &Core, query: &str| {
        let found = core.ask::<talk::Search>(json!({ "threadId": own, "query": query })).await.matches;
        found.into_iter().flat_map(|found| found.excerpts).collect::<Vec<_>>()
    };
    // Its agent repeats each of them.
    assert_eq!(find(&core, "paint").await, ["At last a lick of paint", "At last a lick of paint", "Then paint it"]);
    assert_eq!(find(&core, "lick door").await[..2], ["At last a lick of paint", "Open the door"]);
    core.turn(other, "Le caf\u{e9} cr\u{e8}me, v0.3").await;
    for query in ["cafe-creme", "caf\u{e9},creme", "v0.3"] {
        assert_eq!(find(&core, query).await.len(), 2, "{query}");
    }
    for query in ["creme-cafe", "v0.4"] {
        assert_eq!(find(&core, query).await, [""; 0], "{query}");
    }
}

/// Somebody may ask much later why something was done so.
#[tokio::test]
async fn an_agent_finds_and_reads_what_was_put_away() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let own = core.thread(&folder).await.id;
    let mut away = vec![];
    for how in ["done", "archived", "deleted"] {
        let id = core.thread(&folder).await.id;
        core.turn(id, "We paint the door blue").await;
        match how {
            "deleted" => drop(core.ask::<threads::Remove>(json!({ "threadId": id })).await),
            _ => drop(core.ask::<threads::Archive>(json!({ "threadId": id, "onlyIfIdle": how == "done" })).await),
        }
        away.push((id, how));
    }
    let told = said(&mut core, own, &commands(["threads find door blue", "threads"])).await;
    for (id, how) in away {
        assert_eq!(told.matches(&id.to_string()).count(), 1, "it is found, and no list has it:\n{told}");
        holds(&told, &[&format!("{how}: to read only")]);
        let lines = [&format!("threads read {id}"), &format!("send {id} Is it dry?")];
        holds(&said(&mut core, own, &commands(lines)).await, &["We paint the door blue", "error: "]);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_puts_itself_away_once_read() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [watched, left, busy] =
        [core.thread(&folder).await.id, core.thread(&folder).await.id, core.thread(&folder).await.id];
    holds(
        &said(&mut core, watched, &commands(["thread done"])).await,
        &["This thread goes to Done when this turn ends, or"],
    );
    let put_away = row(&core, watched).await;
    assert_eq!((&put_away["archived"], &put_away["unread"]), (&json!(true), &json!(false)));

    // Nobody looks at this one: its answer waits for its reader, also through a restart.
    core.call::<threads::Unsubscribe>(ThreadParams { thread_id: left }).await;
    core.prompt(left, &format!("{}the answer", commands(["thread done"]))).await;
    core.hear::<threads::Updated>(|threads::Updated(row)| {
        let row = json!(row);
        row["id"] == json!(left) && row["agentDoneAt"].is_number()
    })
    .await;
    assert_eq!(row(&core, left).await["archived"], json!(false));
    core.crash().await;
    let mut core = Core::start(&folder).await;
    core.ask::<threads::MarkRead>(json!({ "threadId": left })).await;
    let put_away = row(&core, left).await;
    assert_eq!((&put_away["archived"], &put_away["agentDoneAt"]), (&json!(true), &Value::Null));

    // One whose subagent still works stays, and says so.
    core.subscribe(busy).await;
    said(&mut core, busy, &commands(["delegate spawn /ask now?", "thread done --now"])).await;
    assert_eq!(row(&core, busy).await["archived"], json!(false));
    let note = core.last_words(busy).await;
    holds(
        &note,
        &["The agent asked to put this thread in Done; it stays open: threadId: a turn is still running in \""],
    );

    // What its person writes meanwhile is answered first.
    let followed = core.thread(&folder).await.id;
    core.prompt(followed, &format!("{}/ask Shall I?", commands(["thread done"]))).await;
    let Asked(question) = core.hear::<Asked>(|asked| asked.0.thread_id == followed).await;
    let more = json!({ "threadId": followed, "prompt": "One more thing", "clientRequestId": "more" });
    core.ask::<composer::Enqueue>(more).await;
    let yes = json!({ "threadId": followed, "questionId": question.id, "optionIds": [], "text": "Yes" });
    core.ask::<questions::Answer>(yes).await;
    let line = "it stays open: the user wrote a message that waits to be sent";
    let is_said = async || core.messages(followed).await.iter().any(|message| words(&message.parts).contains(line));
    soon("it says why it stays", is_said).await;
    assert_eq!(row(&core, followed).await["archived"], json!(false));
    core.stop().await;
}

#[tokio::test]
async fn an_agent_starts_a_conversation_and_has_its_first_answer() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let from = core.thread(&folder).await.id;
    let brief = "thread new project /run boite thread new project deeper --title Helper";
    let told = said(&mut core, from, &commands([brief])).await;
    holds(
        &told,
        &["title: Helper\nproject: project\n", "Its first answer comes back to you as a message; do not poll."],
    );
    let made: ThreadId = told.lines().find_map(|line| line.strip_prefix("thread: ")).unwrap().parse().unwrap();

    // What it answered wakes the one that started it.
    let turn = core.hear::<Finished>(|event| event.0.thread_id == from).await.0;
    assert_eq!(turn.execution.operation, Some(Operation::Coordination));
    let first = core.messages(made).await.remove(0);
    holds(&words(&first.parts), &["This thread was started by the agent of thread \"", "not typed by the user."]);
    let answer = letters(&core, from).await;
    assert_eq!(answer.len(), 1);
    assert_eq!((&answer[0].letter.from.thread_id, answer[0].letter.origin), (&made.into(), Origin::Agent));
    let refusal = "a thread an agent started cannot start another until the user writes in it; ask the agent of";
    holds(&answer[0].letter.text, &["Helper: done\n", refusal]);

    // It is told once: what the user says there later is between them.
    core.subscribe(made).await;
    said(&mut core, made, "and now?").await;
    assert_eq!(letters(&core, from).await.len(), 1);
    let child = spawn(&core, from, &commands(["thread new project x"])).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    holds(&core.last_words(child).await, &["a delegated agent or workflow step cannot start threads; ask its parent"]);
    core.stop().await;
}

/// What the owner says to the card of a change of model.
async fn decide(core: &Core, card: &Question, choice: &str) {
    assert_eq!(json!(card)["modelSwitch"], true);
    let given = json!({ "threadId": card.thread_id, "questionId": card.id, "optionIds": [choice] });
    core.ask::<questions::Answer>(given).await;
}

#[tokio::test]
async fn an_agent_changes_its_model_and_that_of_its_subagent() {
    let folder = Folder::new();
    let system = std::env::consts::OS;
    let profile = json!({ system: {
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "env": { "BOITE_ECHO_MODELS": "small large" },
    } });
    crate::providers::describe(&folder, "lister", json!([]), json!({ "profiles": profile }));
    let mut core = Core::start(&folder).await;
    let id = core.thread_with(&folder, "lister").await.id;

    let told = said(&mut core, id, &commands(["thread model lister/huge", "thread model lister/large"])).await;
    holds(
        &told,
        &["model: name an exact provider/model listed for a connected account", "Applies from your next turn, once"],
    );
    let card = core.hear::<Asked>(|_| true).await.0;
    decide(&core, &card, "allow").await;
    holds(
        &card.text,
        &["Switch this conversation from lister/", " to lister/large (default effort) from the next turn?"],
    );
    assert_eq!(row(&core, id).await["model"], "large");
    // It was trusted with the next ones.
    said(&mut core, id, &commands(["thread model lister/small"])).await;
    assert_eq!(row(&core, id).await["model"], "small");

    // That of a subagent does not wait for its turn, which goes on where it was.
    let child = spawn(&core, id, "/ask now?").await;
    core.hear::<Asked>(|asked| asked.0.thread_id == child).await;
    // It hears of the question first.
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    let turn = core.prompt(id, &commands([&format!("thread model lister/large --thread {child} --now")])).await.id;
    let card = core.hear::<Asked>(|asked| asked.0.thread_id == id).await.0;
    core.finished(turn).await;
    let told = core.messages(id).await.iter().map(|message| words(&message.parts)).collect::<String>();
    holds(&told, &["Waiting for the owner's approval in this conversation; then its running turn stops"]);
    // Nobody answers or skips it in the name of another conversation.
    let elsewhere = json!({ "threadId": child, "questionId": card.id, "optionIds": ["once"], "text": null });
    let answered = core.refused::<questions::Answer>(elsewhere.clone()).await.message;
    let skipped = core.refused::<questions::Skip>(elsewhere).await.message;
    assert_eq!([answered, skipped], ["the question belongs to another thread"; 2].map(String::from));
    decide(&core, &card, "once").await;
    let turn = core.hear::<Finished>(|event| event.0.thread_id == child && event.0.status == TurnStatus::Done).await.0;
    assert_eq!(turn.execution.model.as_deref(), Some("large"));
    holds(&core.last_words(child).await, &["Your parent switched your model to lister/large (default effort)"]);
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    // The echo of a letter is not a letter.
    let read = core.messages(id).await.into_iter().filter(|message| message.head.role == Role::System);
    let read = read.map(|message| words(&message.parts)).collect::<Vec<_>>().join("\n");
    assert_eq!(read.matches(r#""origin":"result""#).count(), 1, "a turn stopped for the change has no result:\n{read}");
    core.stop().await;
}

#[tokio::test]
async fn what_an_agent_asked_for_is_not_wanted_after_another_choice_or_a_failure() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let id = core.thread(&folder).await.id;
    let level = |level: &str| commands([&format!("thread model --effort {level}")]);
    said(&mut core, id, &level("low")).await;
    let card = core.hear::<Asked>(|_| true).await.0;
    assert_eq!(card.text, "Change effort from high to low in this conversation from the next turn?");
    decide(&core, &card, "allow").await;
    said(&mut core, id, &level("high")).await;
    assert_eq!(row(&core, id).await["effort"], "high", "it was trusted with it");

    // The owner chooses again, so the agent has to ask again. It has to of another core too.
    core.change(id, json!({ "effort": "low" })).await;
    said(&mut core, id, &level("high")).await;
    let card = core.hear::<Asked>(|_| true).await.0;
    // The next prompt comes before the answer, and its turn fails.
    let turn = core.prompt(id, &format!("{}/fail no", level("high"))).await.id;
    core.hear::<questions::Answered>(|event| event.question_id == card.id && event.answer.is_none()).await;
    assert_eq!(core.finished(turn).await.status, TurnStatus::Error);
    let left = core.ask::<questions::List>(json!({ "threadId": id })).await;
    assert_eq!((left.len(), &row(&core, id).await["effort"]), (0, &json!("low")));

    // Nor is it once its owner said something more to that turn.
    let turn = core.prompt(id, &format!("{}/ask ready?", level("high"))).await;
    let question = core.hear::<Asked>(|_| true).await.0;
    core.steer(&turn, "Stay where you are").await;
    core.reply(&question, "yes").await;
    core.finished(turn.id).await;
    let left = core.ask::<questions::List>(json!({ "threadId": id })).await;
    assert_eq!((left.len(), &row(&core, id).await["effort"]), (0, &json!("low")));

    said(&mut core, id, &level("high")).await;
    let card = core.hear::<Asked>(|_| true).await.0;
    decide(&core, &card, "allow").await;
    core.stop().await;
    let mut core = Core::reopen(&folder, id).await;
    // A long conversation is read again as a whole: the card says so, and offers no trust for the next time.
    said(&mut core, id, &format!("/context 150000\n{}", level("low"))).await;
    let card = core.hear::<Asked>(|_| true).await.0;
    holds(
        &card.text,
        &["from the next turn? The next turn may resend the entire conversation without its prompt cache."],
    );
    assert_eq!(card.options.iter().map(|option| &*option.id).collect::<Vec<_>>(), ["refuse", "once"]);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_goes_on_with_the_model_of_another_agent() {
    let folder = Folder::new();
    let system = std::env::consts::OS;
    let profile = json!({ system: {
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "env": { "BOITE_ECHO_MODELS": "small large" },
        "isolation": { "HERMES_HOME": "{isolationDir}" },
    } });
    let more = json!({ "profiles": profile, "auth": { "kind": "api-key" } });
    crate::providers::describe(&folder, "payer", json!([]), more);
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let own = row(&core, id).await["accountId"].clone();
    let add = |label: &str| json!({ "providerId": "payer", "label": label, "useDefaultLocation": false });
    let [first, second] =
        [core.ask::<accounts::Add>(add("One")).await.id, core.ask::<accounts::Add>(add("Two")).await.id];
    for account in core.ask::<accounts::List>(json!({})).await {
        if account.provider_id == "payer" && ![first, second].contains(&account.id) {
            core.ask::<accounts::Remove>(json!({ "accountId": account.id })).await;
        }
    }

    let tries = [
        "thread model payer/large".to_string(),
        format!("thread model payer/large --account {}", own.as_str().unwrap()),
        format!("thread model payer/huge --account {second}"),
        format!("thread model payer/large --account {first}"),
    ];
    let told = said(&mut core, id, &commands(tries.each_ref().map(String::as_str))).await;
    holds(
        &told,
        &[
            &format!("account: payer has 2 connected accounts this thread may use; name one: {first}, {second}"),
            &format!("account: expected a connected payer account this thread may use: {first}, {second}"),
            "model: name an exact provider/model listed for a connected account",
            "Applies from your next turn, once",
        ],
    );
    // The account is gone by the time the owner says yes.
    let card = core.hear::<Asked>(|_| true).await.0;
    core.ask::<accounts::Remove>(json!({ "accountId": first })).await;
    models::refuses(&core, &card, "model-account").await;
    assert_eq!(row(&core, id).await["accountId"], own);

    // Only one is left, which needs no name.
    said(&mut core, id, &commands(["thread model payer/large"])).await;
    let card = core.hear::<Asked>(|_| true).await.0;
    holds(
        &card.text,
        &[
            &format!(" to payer/large (default effort) on account “Two” ({second}) from the next turn?"),
            "A new session starts on that account",
            "That account is billed per token.",
        ],
    );
    assert!(!json!(card.options).to_string().contains("allow"), "who pays is asked every time");
    decide(&core, &card, "once").await;
    let now = row(&core, id).await;
    assert_eq!(
        (&now["providerId"], &now["accountId"], &now["model"]),
        (&json!("payer"), &json!(second), &json!("large"))
    );
    let switch = core.turn(id, "still there?").await.switched.expect("the turn says where it went");
    assert_eq!((json!(switch.from.account_id), switch.to.account_id), (own, second));
    core.stop().await;
}

#[tokio::test]
async fn what_another_wrote_to_an_agent_that_gives_it_back_says_so_again() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let turn = core.prompt(other, "/deaf\n/ask ready?").await.id;
    let question = core.hear::<Asked>(|_| true).await.0;
    core.prompt(one, &commands([&format!("send {other} The door is open")])).await;
    core.hear::<Started>(|event| event.0.head.thread_id == other && event.0.head.role == Role::System).await;
    core.reply(&question, "yes").await;
    core.finished(turn).await;
    let next = core.hear::<Finished>(|event| event.0.thread_id == other).await.0;
    assert_eq!(next.execution.operation, Some(Operation::Coordination));
    holds(&core.last_words(other).await, &["\"text\":\"The door is open\""]);
}

#[tokio::test]
async fn an_agent_asks_another_and_gets_one_answer() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    said(&mut core, other, "I paint the shed").await;
    said(&mut core, other, "The Ivy-green of v0.3.2").await;

    let asking = core.prompt(one, &commands([&format!("send {other} Which colour? --wait --timeout 60")])).await.id;
    let woken = core.hear::<Finished>(|event| event.0.thread_id == other).await.0;
    assert_eq!(woken.execution.operation, Some(Operation::Coordination));
    let question = letters(&core, other).await.remove(0).letter;
    let wrote = (question.from.project.as_deref(), question.from.agent.as_deref(), question.to_project.as_deref());
    assert_eq!(wrote, (Some("project"), Some("echo echo"), Some("project")));
    let heard = core.last_words(other).await;
    holds(
        &heard,
        &["messages from OTHER AGENTS, NOT the user", "\"relation\":\"same project\"", "\"text\":\"Which colour?\""],
    );
    let reply = core.prompt(other, &commands([&format!("send {} blue as the sky", question.id)])).await.id;
    let mut left = vec![asking, reply];
    let is_last = |event: &Finished| {
        left.retain(|turn| *turn != event.0.id);
        left.is_empty()
    };
    core.hear::<Finished>(is_last).await;
    let told = core.last_words(one).await;
    holds(&told, &["status: ", &format!("<- from {other} "), "\n    blue as the sky\n"]);
    // The command had it, so no turn repeats it.
    let kept = letters(&core, one).await;
    assert_eq!(kept.iter().map(|seen| seen.letter.status).collect::<Vec<_>>(), [LetterStatus::Delivered; 2]);
    assert_eq!(row(&core, one).await["status"], json!(ThreadStatus::Idle));

    let lines = [
        "threads",
        "threads search paint shed",
        "threads search v0.3 vy-gree",
        &format!("threads read {other} --last 10"),
        &format!("threads log {other}"),
    ];
    let told = said(&mut core, one, &commands(lines)).await;
    holds(
        &told,
        &[
            // Its agent may have given it a title by then.
            &other.to_string(),
            "I paint the shed\"  (project, this machine, idle (not working), echo",
            "matched: ",
            "The Ivy-green of v0.3.2",
            " user:\n    I paint the shed\n",
            &format!("-> to {other} "),
            &format!("(id {})\n    Which colour?\n", question.id),
        ],
    );
    assert_eq!(told.matches("matched: ").count(), 2, "{told}");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_reaches_whom_the_owner_lets_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let far = stranger(&core, &folder).await;
    let [one, near] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    // With `@` it is one of this machine, whatever is listed: the core says why it cannot be reached.
    let write = |to: ThreadId| commands([&format!("send @{to} hello"), &format!("threads read @{to}")]);
    let told = said(&mut core, one, &commands([&format!("send {far} hello")])).await;
    holds(&told, &["no reachable thread has this address"]);
    let told = said(&mut core, one, &write(far)).await;
    holds(&told, &["error: the setting coordinationReach is \"project\" on this machine"]);
    core.ask::<settings::Set>(json!({ "coordinationReach": "machine" })).await;
    holds(&said(&mut core, one, &write(far)).await, &["id: ", "status: "]);
    core.hear::<Finished>(|event| event.0.thread_id == far).await;

    // The address that the list gives, with the name of the machine in it, is one that a letter can have.
    let own = core.ask::<talk::Get>(json!({ "threadId": one })).await.own.core_id;
    let lines = ["threads --json", &format!("threads send {own}/{far} Is it dry? --json")];
    let told = said(&mut core, one, &commands(lines)).await;
    assert_eq!(told.matches(&format!("\"coreId\":\"{own}\"")).count(), 5, "three are listed, and two ends:\n{told}");
    core.hear::<Finished>(|event| event.0.thread_id == far).await;
    let abroad = commands([&format!("send {}/{far} hello", "f".repeat(64))]);
    let told = said(&mut core, one, &abroad).await;
    holds(&told, &["error: the setting coordinationReach is \"machine\" on this machine", "coordinationReach group"]);

    let allow = |thread: ThreadId, mode: &str, paused: bool| json!({ "threadId": thread, "config": { "mode": mode, "resources": "", "remote": true, "paused": paused } });
    core.ask::<talk::Configure>(allow(near, "off", false)).await;
    let told = said(&mut core, one, &write(near)).await;
    holds(&told, &["error: recipient is unavailable or coordination is disabled\n"]);
    // One that is paused hears it all later.
    core.ask::<talk::Configure>(allow(near, "brief", true)).await;
    said(&mut core, one, &write(near)).await;
    assert_eq!(letters(&core, near).await[0].letter.status, LetterStatus::Received);
    assert!(core.messages(near).await.is_empty());
    core.crash().await;
    let mut core = Core::start(&folder).await;
    core.subscribe(near).await;
    core.ask::<talk::Configure>(allow(near, "brief", false)).await;
    core.hear::<Finished>(|event| event.0.thread_id == near).await;
    assert_eq!(letters(&core, near).await[0].letter.status, LetterStatus::Delivered);
    core.stop().await;

    // A month later nobody asks for them.
    let journal = folder.journal();
    let month = "UPDATE letters SET data = json_set(data, '$.createdAt', data ->> 'createdAt' - 2592000000)";
    journal.execute(month, []).unwrap();
    assert_eq!(journal.execute("UPDATE timers SET at = 0 WHERE what = '\"OldLetters\"'", []).unwrap(), 1);
    let core = Core::start(&folder).await;
    assert!(letters(&core, near).await.is_empty() && letters(&core, far).await.is_empty());
    core.stop().await;
}

/// An address says `here` for this machine, as the lists of an agent do, whatever the owner lets it reach.
#[tokio::test]
async fn here_is_this_machine_in_every_address() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let [one, near] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.ask::<settings::Set>(json!({ "coordinationReach": "project" })).await;
    for core_id in ["here", "local"] {
        let address = json!({ "coreId": core_id, "threadId": near });
        let found = core.ask::<talk::Read>(json!({ "threadId": one, "target": address })).await;
        assert_eq!(found.contact.thread_id, near, "{core_id}");
        core.ask::<talk::Send>(json!({ "threadId": one, "to": address, "text": "hello", "requestId": core_id })).await;
    }
    assert_eq!(letters(&core, near).await.len(), 2);
    core.stop().await;
}

/// One that works for another is found, read and written to as any other, also by those who work beside it.
#[tokio::test]
async fn an_agent_finds_the_subagents_of_another() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [lead, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let child = spawn(&core, lead, "I sand the door\n/allow rest").await;
    core.hear::<Requested>(|asked| asked.0.thread_id == child).await;
    let lines = ["threads", "threads search sand door", &format!("send {child} Is it smooth?")];
    let beside = spawn(&core, lead, &commands(lines)).await;
    core.hear::<Finished>(|event| event.0.thread_id == beside).await;
    let told = [core.last_words(beside).await, said(&mut core, other, &commands(lines)).await];
    for told in told {
        holds(&told, &["matched: ", "id: ", "status: "]);
        assert!(told.matches(&child.to_string()).count() >= 2, "it is listed and found:\n{told}");
    }
    let wrote: Vec<_> = letters(&core, child).await.into_iter().map(|seen| seen.letter.from.thread_id).collect();
    assert_eq!(wrote, [beside, other].map(End::from));
    core.stop().await;
}

#[tokio::test]
async fn a_letter_has_a_conversation_go_on_after_an_error() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.turn(other, "the long job\n/fail out of credit").await;
    assert!(core.row(other).await.retry.is_some());
    said(&mut core, one, &commands([format!("send {other} there is credit again")])).await;
    let next = core.hear::<Finished>(|event| event.0.thread_id == other).await.0;
    assert_eq!((next.status, next.execution.operation), (TurnStatus::Done, Some(Operation::Resume)));
    holds(&core.last_words(other).await, &["Your previous turn ended on an error", "there is credit again"]);
    assert_eq!(letters(&core, other).await[0].letter.status, LetterStatus::Delivered);
    core.stop().await;
}

#[tokio::test]
async fn letters_wake_a_stopped_conversation_once_a_person_writes() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let thread = core.thread(&folder).await.id;
    let is_held = async |core: &Core| core.ask::<talk::Get>(json!({ "threadId": thread })).await.auto_paused;
    let turn = core.prompt(thread, "/hear").await;
    core.stop_turn(&turn).await;
    assert!(is_held(&core).await);
    let other = core.thread(&folder).await.id;
    let letter = json!({ "threadId": thread, "to": { "coreId": "local", "threadId": other }, "text": "Is it done?",
        "requestId": "one" });
    let why = core.refused::<talk::Send>(letter.clone()).await.message;
    assert!(why.contains("this conversation was stopped"), "{why}");
    // The turn of a loop is no word of that person. What is said in it is.
    let tick = json!({ "threadId": thread, "loop": { "prompt": "/hear", "intervalMs": 0, "maxIterations": 1 } });
    core.ask::<activity::SetActivity>(tick).await;
    let turn = core.hear::<turns::Started>(|_| true).await.0;
    assert!(is_held(&core).await);
    core.steer(&turn, "go on").await;
    assert!(!is_held(&core).await);
    core.finished(turn.id).await;

    let turn = core.prompt(thread, "/hear").await;
    core.queue_up(thread, "what waited").await;
    core.stop_turn(&turn).await;
    assert!(!is_held(&core).await, "it is said now");
    core.next_end(thread).await;

    // Whoever stopped it before it tried again goes on with it: that puts it back to work too.
    let turn = core.turn(thread, "the long job\n/fail out of credit").await;
    core.ask::<turns::Stop>(json!({ "threadId": thread })).await;
    assert!(is_held(&core).await);
    core.ask::<turns::Resume>(json!({ "threadId": thread, "turnId": turn.id })).await;
    assert!(!is_held(&core).await);
    let config = json!({ "mode": "brief", "resources": "", "remote": false, "paused": true });
    core.ask::<talk::Configure>(json!({ "threadId": thread, "config": config })).await;
    let why = core.refused::<talk::Send>(letter).await.message;
    assert!(why.contains("paused by the owner"), "{why}");
    core.stop().await;
}

#[tokio::test]
async fn a_fork_tells_its_source_what_it_found() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let source = core.thread(&folder).await.id;
    said(&mut core, source, "one").await;
    let last = core.said_by(Role::Assistant, source).await[0];
    let fork = core.ask::<branches::Fork>(json!({ "threadId": source, "messageId": last })).await.read().unwrap().id;
    let found = |thread: ThreadId| json!({ "threadId": thread, "summary": "It was the cache.", "requestId": "found" });
    let sent = core.ask::<talk::MergeBack>(found(fork)).await;
    assert_eq!(sent.to.thread_id, source);
    assert_eq!(core.ask::<talk::MergeBack>(found(fork)).await.id, sent.id, "the same request is one letter");
    core.hear::<Finished>(|event| event.0.thread_id == source).await;
    holds(&core.last_words(source).await, &["It was the cache."]);
    let why = core.refused::<talk::MergeBack>(found(source)).await;
    assert_eq!(why.message, "threadId: expected a fork with a distinct recorded source");
    core.stop().await;
}
