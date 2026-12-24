//! What a parent and its child wrote each other, where an agent looks for its letters.

use super::{letters, said};
use crate::{
    core::{Folder, commands, holds},
    team::{alone, spawn},
};
use api::{letters::Origin, turns::Finished};
use std::time::Duration;

#[tokio::test]
async fn both_find_their_letters_and_not_those_of_the_core() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "I sand the door").await;
    // The core tells it what the child answered.
    core.hear::<Finished>(|ended| ended.0.thread_id == parent).await;
    let lines = [format!("threads send {child} Make it blue"), format!("threads log {child}"), "threads inbox".into()];
    let told = said(&mut core, parent, &commands(lines)).await;
    let line = format!("-> to {child} \"");
    holds(&told, &["sent this hour: 1", "(your subagent)", "\n    Make it blue\n"]);
    assert_eq!(told.matches(&line).count(), 2, "the log and the inbox have it: {told}");

    let lines = [format!("send {parent} Which blue?"), format!("threads log {parent}")];
    let told = said(&mut core, child, &commands(lines)).await;
    holds(&told, &["(your parent)", "\n    Make it blue\n", "\n    Which blue?\n"]);
    let wrote = letters(&core, parent).await;
    assert_eq!(wrote.len(), 2, "{told}");
    for seen in &wrote {
        assert_eq!(seen.letter.origin, Origin::Agent);
        assert_eq!(seen.letter.expires_at, seen.letter.created_at + Duration::from_secs(15 * 60));
    }

    // An answer by its id goes the way of the team.
    let told = said(&mut core, parent, &commands([format!("send {} The dark one", wrote[1].letter.id)])).await;
    holds(&told, &["message: "]);
    assert_eq!(letters(&core, child).await.len(), 3);
    core.stop().await;
}
