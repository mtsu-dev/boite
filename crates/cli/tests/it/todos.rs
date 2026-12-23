//! The cards of a project and the list of an agent, as both type them.

use crate::core::{Core, Folder, commands};
use api::{threads::ThreadParams, todos};
use serde_json::json;

#[tokio::test]
async fn an_agent_claims_a_card_and_a_person_confirms_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (one, two) = (core.thread(&folder).await.id, core.thread(&folder).await.id);

    let lines = ["todo list", "todo add Fix  the door", "todo add Paint it"];
    let turn = core.prompt(one, &commands(lines)).await;
    let told = core.hear::<todos::Updated>(|told| told.todos.len() == 2).await;
    core.finished(turn.id).await;
    let (paint, door) = (&told.todos[0], &told.todos[1]);
    let said = core.last_words(one).await;
    assert!(said.contains("todos: none\n") && said.contains(&format!("{} open Fix the door\n", door.id)), "{said}");

    // Every conversation of the project has them, and its agent may not have the last word.
    let done = json!({ "threadId": two, "todoId": door.id, "status": "done" });
    let lines = [
        format!("todo claim {}", door.id),
        format!("todo claim {}", door.id),
        format!("todo claim {}", paint.id.replace("todo_", "x")),
        "todo list".into(),
    ];
    core.turn(two, &commands(lines)).await;
    let said = core.last_words(two).await;
    for expected in [
        &format!("{} claimed Fix the door\n", door.id),
        &format!("error: todo {} is already claimed", door.id),
        "error: unknown todo x",
        &format!("{} open Paint it\n{} claimed Fix the door", paint.id, door.id),
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    let confirmed = core.ask::<todos::Update>(done).await;
    assert_eq!((confirmed.status, confirmed.thread_id), (todos::TodoStatus::Done, Some(two)));
    core.turn(one, &format!("/run boite todo claim {}", door.id)).await;
    let said = core.last_words(one).await;
    assert!(said.contains("is done: only the user reopens a card they confirmed"), "{said}");
    core.ask::<todos::Remove>(json!({ "threadId": two, "todoId": door.id })).await;
    let left = core.call::<todos::List>(ThreadParams { thread_id: one }).await;
    assert_eq!(left.iter().map(|todo| &*todo.text).collect::<Vec<_>>(), ["Paint it"]);
    core.stop().await;
}

/// `printenv` is how the agent shows what it was started with.
#[cfg(unix)]
#[tokio::test]
async fn an_agent_hears_of_the_cards_of_its_own_project() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (own, elsewhere) = (core.thread(&folder).await.id, core.incognito("echo").await.id);
    core.prompt(own, "/run printenv BOITE_AGENT_TOKEN\n/ask ready?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    let token = core.last_words(own).await;
    let (agent, _, mut events) = client::Client::connect(&core.url, token.trim(), "boite").await.unwrap();
    for (thread, text) in [(elsewhere, "Not for it"), (own, "For it")] {
        core.ask::<todos::Add>(json!({ "threadId": thread, "text": text })).await;
    }
    let told = loop {
        let told = events.next().await.expect("the core still runs");
        if told.is::<todos::Updated>() {
            break told.read::<todos::Updated>().unwrap();
        }
    };
    assert_eq!(told.todos.iter().map(|todo| &*todo.text).collect::<Vec<_>>(), ["For it"]);
    let wrong = core.refused::<todos::Update>(json!({ "threadId": own, "todoId": told.todos[0].id, "status": "over" }));
    assert_eq!(wrong.await.message, "a todo is open, claimed, done, not over");

    // It adds none to a list as long as this, until its owner is done with one.
    for number in 2..=200 {
        core.ask::<todos::Add>(json!({ "threadId": own, "text": format!("Card {number}") })).await;
    }
    let one_more = || todos::AddParams { thread_id: own, text: "One more".into() };
    let full = agent.call::<todos::Add>(&one_more()).await.unwrap_err().message;
    assert!(full.contains("fewer than 200 open or claimed cards, this one has 200"), "{full}");
    core.ask::<todos::Update>(json!({ "threadId": own, "todoId": told.todos[0].id, "status": "done" })).await;
    agent.call::<todos::Add>(&one_more()).await.unwrap();
    core.stop().await;
}

#[tokio::test]
async fn an_agent_keeps_its_list_of_tasks() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let lines = [
        "task list",
        "task add Look",
        "task add Fix it",
        "task done 1",
        "task start t2",
        "task remove t1",
        "task clear",
    ];
    core.turn(id, &commands(lines)).await;
    let said = core.last_words(id).await;
    for expected in
        ["tasks: none", "t1 [ ] Look\nt2 [ ] Fix it", "t1 [x] Look\nt2 [ ] Fix it", "t1 [x] Look\nt2 [>] Fix it"]
    {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    core.stop().await;
}
