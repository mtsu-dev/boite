//! What is shown of a conversation to whoever follows it.

use super::said;
use crate::{
    core::{Core, Folder, commands},
    mochis::born_beside,
    team::alone,
};
use api::{
    ThreadId,
    residents::Read,
    threads::{Thread, ThreadStatus, Updated},
};
use serde_json::json;

#[tokio::test]
async fn a_long_answer_says_how_to_read_the_rest() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let near = core.thread(&folder).await;
    let (_, mochi) = born_beside(&mut core, &near, "Pixel").await;
    // Its first letter has two places, as JavaScript counts them.
    let long = format!("\u{1F58C} {}", (0..900).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" "));
    core.turn(near.id, &format!("/say {long}")).await;

    let told = said(&mut core, mochi, &commands([format!("thread show {}", near.id)])).await;
    let (shown, rest) = told.split_once(" of this message. The rest: boite ").expect(&told);
    let (_, at) = shown.rsplit_once("\n[Cut at character ").unwrap();
    let (command, _) = rest.split_once("]\n").unwrap();
    assert!(command.ends_with(&format!(" --offset {at}")), "{command}");
    let rest = long.encode_utf16().skip(at.parse().unwrap()).collect::<Vec<_>>();
    let rest = String::from_utf16(&rest).unwrap();
    let read = said(&mut core, mochi, &commands([command])).await;
    assert!(read.contains(&rest) && !read.contains("w0 "), "{read}");

    let row = core.ask::<Read>(json!({ "threadId": mochi, "target": near.id })).await;
    let answer = row.last_answer.unwrap();
    assert!(answer.encode_utf16().count() <= 4_000 && answer.ends_with(&format!("{command}]")), "{answer}");
    core.stop().await;
}

/// The row of a conversation once it is so.
async fn once(core: &mut Core, id: ThreadId, status: ThreadStatus) -> Thread {
    let is_so = |row: &Updated| row.0.read().is_ok_and(|row| (row.id, row.status) == (id, status));
    core.hear::<Updated>(is_so).await.0.read().unwrap()
}

/// One whose agent works on something that no person wrote would look stuck.
#[tokio::test]
async fn it_is_active_from_when_it_works_and_when_it_waits() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.prompt(one, &commands([format!("send {other} Is it dry?")])).await;
    let works = once(&mut core, other, ThreadStatus::Running).await;
    assert_eq!(Some(works.updated_at), works.running_since);
    core.next_end(other).await;

    core.prompt(other, "/ask Which colour?").await;
    let waits = once(&mut core, other, ThreadStatus::Waiting).await;
    assert_eq!(Some(waits.updated_at), waits.waiting_since);
    core.stop().await;
}
