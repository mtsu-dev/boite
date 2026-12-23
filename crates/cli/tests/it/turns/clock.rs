//! Since when a request goes on, and how long its turn stood on a person.

use super::turns;
use crate::{
    core::{Core, Folder, soon},
    team::{alone, spawn},
};
use api::{
    Time,
    permissions::Requested,
    questions::Asked,
    team::Send,
    turns::{Operation, Turn, TurnStatus},
};
use serde_json::json;

#[tokio::test]
async fn a_request_goes_on_through_the_turns_boite_adds() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread(&folder).await.id;
    assert_eq!(core.row(thread).await.request_since, None);

    let first = core.turn(thread, "/leave 1500 the build\nstarted").await;
    let row = core.row(thread).await;
    assert_eq!((row.running_since, row.request_since), (None, first.started_at), "what it left running is still asked");

    // The agent speaks again once the build is over.
    let own = async || turns(&core, thread).await.into_iter().nth(1).filter(|turn: &Turn| turn.finished_at.is_some());
    soon("its own turn is over", async || own().await.is_some()).await;
    assert_eq!(own().await.unwrap().execution.operation, Some(Operation::Background));
    soon("nothing is asked any more", async || core.row(thread).await.request_since.is_none()).await;

    let next = core.prompt(thread, "/ask And now?").await;
    let Asked(asked) = core.hear::<Asked>(|_| true).await;
    let row = core.row(thread).await;
    assert_eq!(row.request_since, row.running_since, "a person asks something new");
    core.reply(&asked, "yes").await;
    core.finished(next.id).await;
    core.stop().await;
}

#[tokio::test]
async fn a_letter_to_an_agent_at_rest_is_a_request_of_its_own() {
    let folder = Folder::new();
    let core = alone(&folder).await;
    let writer = core.thread(&folder).await.id;
    let reader = spawn(&core, writer, "first").await;
    let is_over = async || turns(&core, reader).await.first().is_some_and(|turn| turn.finished_at.is_some());
    soon("its task is done", is_over).await;
    let letter = json!({ "threadId": writer, "toThreadId": reader, "text": "Which one?", "requestId": "1" });
    core.ask::<Send>(letter).await;
    soon("it reads the letter", async || turns(&core, reader).await.len() == 2).await;
    assert_eq!(turns(&core, reader).await[1].execution.opens_request, Some(true));
    core.stop().await;
}

#[tokio::test]
async fn the_time_a_turn_stands_on_a_person_is_not_its_work() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/allow ls\n/ask Which one?").await;
    let Requested(asked) = core.hear::<Requested>(|_| true).await;
    let row = core.row(thread).await;
    assert_eq!(row.waited, Some(0));
    assert!(row.waiting_since >= row.running_since, "{:?}", row.waiting_since);
    core.allow(asked.id).await;
    let Asked(asked) = core.hear::<Asked>(|_| true).await;
    core.crash().await;

    // It stood there for an hour while no core ran.
    let earlier = |field: &str| {
        let hour = 3_600_000;
        format!("UPDATE threads SET data = json_set(data, '$.{field}', data ->> '$.{field}' - {hour})")
    };
    folder.journal().execute(&earlier("waitingSince"), []).unwrap();
    let mut core = Core::start(&folder).await;
    core.subscribe(thread).await;
    core.reply(&asked, "this one").await;
    let done = core.finished(turn.id).await;
    assert_eq!(done.status, TurnStatus::Done);
    let waited = done.waited.unwrap();
    assert!((3_600_000..3_660_000).contains(&waited), "{waited}");
    let row = core.row(thread).await;
    assert_eq!((row.waited, row.waiting_since, row.request_since), (None, None, None::<Time>));
    let next = core.turn(thread, "nobody is asked").await;
    assert_eq!(next.waited, None);
    core.stop().await;
}
