//! Mochis that become one, and what they follow on another machine.

use super::Pair;
use crate::{
    core::{Core, soon},
    merges::{at_rest, merge, rested},
    mochis::{count, snapshot},
};
use api::{merges::Undo, mochis::Origin, residents};
use serde_json::json;

/// Mochis that become one follow there what each did, and have it back once they are taken apart.
#[tokio::test]
async fn mochis_that_become_one_keep_what_they_follow_elsewhere() {
    let mut pair = Pair::new(false, false).await.unwrap();
    pair.lets(true).await;
    let (bob, his) = at_rest(&mut pair.near.core, &pair.near.folder, "Bob").await;
    let (other, memo) = (pair.other, pair.far.core.thread(&pair.far.folder).await.id);
    pair.put(other, true).await.unwrap();
    for target in [other, memo] {
        let words = json!({ "threadId": his, "machine": pair.far.id, "target": target, "text": "A note.",
            "requestId": target });
        pair.near.core.ask::<residents::Send>(words).await;
    }
    let follows = async |core: &Core, mochi: api::MochiId| {
        let shown = snapshot(core).await.watches;
        let mut own: Vec<_> = shown.into_iter().filter(|watch| watch.agent_id == mochi).collect();
        own.sort_by_key(|watch| watch.thread_id != other);
        own.into_iter().map(|watch| (watch.thread_id, watch.origin)).collect::<Vec<_>>()
    };
    let bobs = [(other, Origin::Touched), (memo, Origin::Touched)];
    assert_eq!(follows(&pair.near.core, bob).await, bobs);
    rested(&mut pair.near.core, pair.mochi).await;
    rested(&mut pair.near.core, bob).await;
    let both = merge(&pair.near.core, &[pair.mochi, bob], "Both").await.agent_id;
    assert_eq!(follows(&pair.near.core, both).await, [(other, Origin::Followed), (memo, Origin::Touched)]);
    let known = async |mochi: api::MochiId| {
        count(&pair.far.folder, &format!("SELECT count(*) FROM stewards_desk WHERE mochi = '{mochi}'"))
    };
    soon("the other machine knows that one", async || known(both).await == 2 && known(bob).await == 0).await;

    rested(&mut pair.near.core, both).await;
    // What waits to be told goes back to the one that follows it.
    let waits = format!(
        "INSERT INTO facts (mochi, key, text, thread, wakes, needs, at) VALUES ('{both}', 'remote:news', 'Dry.', '{memo}', 0, 0, 1)"
    );
    pair.near.folder.journal().execute_batch(&waits).unwrap();
    pair.near.core.ask::<Undo>(json!({ "agentId": both })).await;
    let told = format!("SELECT count(*) FROM facts WHERE key = 'remote:news' AND mochi = '{bob}'");
    assert_eq!(count(&pair.near.folder, &told), 1);
    assert_eq!(follows(&pair.near.core, pair.mochi).await, [(other, Origin::Followed)]);
    assert_eq!(follows(&pair.near.core, bob).await, bobs);
    soon("it knows each again", async || known(both).await == 0 && known(bob).await == 2).await;
}
