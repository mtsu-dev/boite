//! What can be done to a conversation, as it goes from one state to the next.

use crate::{
    core::{Core, Folder},
    devices::paired,
};
use api::{
    accounts,
    capabilities::{Capabilities, Capability, Get, Reason},
    providers::SetEnabled,
    questions,
    threads::{Archive, ThreadParams},
};
use serde_json::json;

fn why(what: Capability) -> Option<Reason> {
    assert_eq!(what.available, what.supported && what.reason.is_none(), "{what:?}");
    what.reason
}

#[tokio::test]
async fn what_can_be_done_follows_the_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let phone = paired(&core).await;
    let id = core.thread(&folder).await.id;
    let look = async |core: &Core| -> Capabilities {
        let can = core.call::<Get>(ThreadParams { thread_id: id }).await;
        let seen = phone.call::<Get>(&ThreadParams { thread_id: id }).await.unwrap();
        assert_eq!(json!(can), json!(seen), "a phone is told the same");
        can
    };
    let new = look(&core).await;
    assert_eq!((new.thread_id, &*new.provider_id, new.protocol.as_deref()), (id, "echo", Some("echo")));
    assert_eq!([new.steering, new.compaction].map(why), [Some(Reason::NotRunning), Some(Reason::NoSession)]);
    assert_eq!([new.fork.seeded, new.rewind.seeded].map(why), [Some(Reason::NoHistory); 2]);
    assert_eq!([new.questions, new.btw].map(why), [Some(Reason::NoRequest), None]);

    core.turn(id, "one").await;
    let said = look(&core).await;
    assert_eq!([said.compaction, said.fork.seeded, said.rewind.seeded].map(why), [None; 3]);

    let turn = core.prompt(id, "/ask which?").await;
    core.hear::<questions::Asked>(|_| true).await;
    let busy = look(&core).await;
    assert_eq!([busy.steering, busy.questions, busy.fork.seeded].map(why), [None; 3]);
    assert_eq!([busy.compaction, busy.rewind.seeded].map(why), [Some(Reason::Busy); 2]);

    core.ask::<Archive>(json!({ "threadId": id, "archived": true })).await;
    core.finished(turn.id).await;
    let away = look(&core).await;
    assert_eq!([away.btw, away.compaction, away.rewind.seeded].map(why), [Some(Reason::Archived); 3]);
    assert_eq!(why(away.fork.seeded), None, "it can still be copied");

    core.ask::<Archive>(json!({ "threadId": id, "archived": false })).await;
    core.ask::<SetEnabled>(json!({ "providerId": "echo", "enabled": false })).await;
    let off = look(&core).await;
    assert_eq!([off.btw, off.compaction, off.fork.seeded].map(why), [Some(Reason::ProviderDisabled); 3]);
    assert!(off.btw.supported && off.compaction.supported, "what it can do does not depend on the switch");

    core.ask::<SetEnabled>(json!({ "providerId": "echo", "enabled": true })).await;
    let account = core.row(id).await.account_id;
    core.ask::<accounts::Remove>(json!({ "accountId": account })).await;
    let gone = look(&core).await;
    assert_eq!([gone.btw, gone.compaction, gone.fork.seeded].map(why), [Some(Reason::AccountUnavailable); 3]);
    assert_eq!(gone.images.supported, off.images.supported, "nor on the account");
    core.stop().await;
}
