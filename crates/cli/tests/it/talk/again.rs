//! A letter that is sent once more, and one that nobody can get.

use super::{letters, said};
use crate::{
    core::{Folder, commands, holds},
    team::alone,
};

/// An agent whose command was cut does not know whether its letter left.
#[tokio::test]
async fn one_that_is_sent_again_is_waited_for_again() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let line = format!("send {other} Is it dry? --request-id dry --wait --timeout 1");
    let told = said(&mut core, one, &commands([&line, &line])).await;
    assert_eq!(told.matches("no answer within 1s").count(), 2, "{told}");
    let sent = letters(&core, other).await;
    assert_eq!(sent.len(), 1, "{told}");
    assert_eq!(told.matches(&format!("id: {}\n", sent[0].letter.id)).count(), 2, "{told}");
    core.stop().await;
}

/// It is on no other machine either, so no setting would help.
#[tokio::test]
async fn an_id_that_is_none_is_said_to_be_unknown() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let one = core.thread(&folder).await.id;
    let told = said(&mut core, one, &commands(["send @thr_nope hello"])).await;
    holds(&told, &["error: unknown thread thr_nope\n"]);
    core.stop().await;
}

/// A script reads the letters themselves, as it does those of `threads log`.
#[tokio::test]
async fn what_was_waited_for_is_also_there_as_json() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let waiting = core.prompt(one, &commands(["threads wait --timeout 60 --json"])).await.id;
    core.prompt(other, &commands([format!("send {one} It is dry")])).await;
    core.finished(waiting).await;
    holds(&core.last_words(one).await, &["\"text\":\"It is dry\""]);
    holds(&said(&mut core, one, &commands(["threads wait --timeout 0 --json"])).await, &["[]"]);
    core.stop().await;
}
