//! What a parent and its child wrote each other, where an agent looks for its letters.

use super::{letters, said};
use crate::{
    core::{Folder, commands, holds},
    team::{alone, spawn},
};
use api::letters::Origin;
use std::time::Duration;

#[tokio::test]
async fn both_find_their_letters_and_not_those_of_the_core() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    // It stays at work: one that is done is out of reach.
    let task = commands([format!("send {parent} Which blue?")]) + "/pause 60000";
    let child = spawn(&core, parent, &task).await;
    core.next_end(parent).await;
    core.rests(parent).await;

    let lines = [format!("threads send {child} Make it blue"), format!("threads log {child}"), "threads inbox".into()];
    let told = said(&mut core, parent, &commands(lines)).await;
    holds(&told, &["sent this hour: 1", "(your subagent)"]);
    for line in [format!("<- from {child} "), format!("-> to {child} \""), "\n    Which blue?\n".into()] {
        assert_eq!(told.matches(&line).count(), 2, "the log and the inbox have {line}: {told}");
    }

    // An answer by its id goes the way of the team.
    let wrote = letters(&core, parent).await;
    let told = said(&mut core, parent, &commands([format!("send {} The dark one", wrote[0].letter.id)])).await;
    holds(&told, &["message: "]);
    let wrote = letters(&core, child).await;
    assert_eq!(
        wrote.iter().map(|seen| &*seen.letter.text).collect::<Vec<_>>(),
        ["Which blue?", "Make it blue", "The dark one"]
    );
    for seen in &wrote {
        assert_eq!(seen.letter.origin, Origin::Agent);
        assert_eq!(seen.letter.expires_at, seen.letter.created_at + Duration::from_secs(15 * 60));
    }
    core.stop().await;
}
