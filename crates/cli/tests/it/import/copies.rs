//! What the Boite before this one kept of the files of its turns.

use super::{Before, next::all_here};
use crate::{
    core::{Core, Folder, soon, write},
    devices::hex,
};
use api::{MessageId, branches::FilesStatus, threads};
use serde_json::{Value, json};
use std::fs;

#[tokio::test]
async fn the_files_of_a_turn_from_before_go_back_with_the_messages() {
    let folder = Folder::new();
    let work = folder.path().join("project");
    write(&work, "app.ts", "after");
    write(&work, "new.ts", "new");
    let before = Before::in_place(&folder);
    let id = before.thread(1, 900);
    before.set(id, &format!("cwd = '{}'", work.display()));
    before.turn(id, 1, "done", "look at it");
    let turn = before.turn(id, 2, "done", "change it");
    let kept = folder.data().join("checkpoints").join(id.to_string());
    let entry = |text: &str| -> Value {
        let hash = hex(text.as_bytes());
        write(&kept, &format!("objects/{hash}"), text);
        json!({ "hash": hash, "mode": 0o644 })
    };
    let list = json!({ "root": host::real(&work).unwrap(), "messages": ["msg_00000000000000000002"],
        "before": { "app.ts": entry("before") }, "after": { "app.ts": entry("after"), "new.ts": entry("new") } });
    fs::write(kept.join(format!("{turn}.json")), zstd::encode_all(&*list.to_string().into_bytes(), 3).unwrap())
        .unwrap();
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    let read = || ["app.ts", "new.ts"].map(|name| fs::read_to_string(work.join(name)).ok());
    let prompt: MessageId = "msg_00000000000000000002".parse().unwrap();
    let back = core.rewind(id, prompt).await.files.unwrap();
    assert_eq!((back.status, back.count), (FilesStatus::Restored, 2), "{:?}", back.reason);
    assert_eq!(read(), [Some("before".into()), None]);
    assert_eq!(core.unrewind(id, prompt).await.unwrap().files.count, 2);
    assert_eq!(read(), ["after", "new"].map(|text| Some(text.into())));

    core.ask::<threads::Remove>(json!({ "threadId": id })).await;
    core.stop().await;
    folder.journal().execute_batch("UPDATE trash SET at = 0; UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    soon("its copies go with it", async || !kept.exists()).await;
    core.stop().await;
}
