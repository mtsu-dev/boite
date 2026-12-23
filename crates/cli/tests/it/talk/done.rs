//! When an agent may not put its own conversation away.

use super::said;
use crate::{
    core::{Folder, commands, holds},
    mochis::born,
    team::alone,
};

/// It is where its person finds it, and where what happens around it is told.
#[tokio::test]
async fn that_of_a_mochi_stays() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let told = said(&mut core, thread, &commands(["thread done --now"])).await;
    holds(&told, &["a mochi's thread stays open"]);
    assert!(!core.row(thread).await.archived);
    core.stop().await;
}
