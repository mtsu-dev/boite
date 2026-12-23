//! What a plugin adds to the window of the app.

use super::*;
use crate::devices::paired;
use api::plugins::{Add, Dev, Inspect, Interfaces, InterfacesChanged, SetEnabled, SetSettings};

fn panel(more: Value) -> Value {
    let mut all = json!({
        "permissions": ["ui"], "provides": { "ui": { "script": "ui/index.js", "style": "ui/style.css" } },
    });
    for (name, value) in more.as_object().unwrap() {
        all[name] = value.clone();
    }
    all
}

async fn shown(client: &Client) -> Vec<Value> {
    json!(client.call::<Interfaces>(&Empty {}).await.unwrap()).as_array().unwrap().clone()
}

#[tokio::test]
async fn an_interface_reaches_every_screen_as_it_is_now() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let settings = json!([{ "key": "loud", "type": "switch", "label": "Loud", "default": false }]);
    let provides = json!({ "ui": { "script": "ui/index.js" } });
    let place = written(&folder, "clock", panel(json!({ "provides": provides, "settings": settings })));
    write(&place, "ui/index.js", "export default 1;");
    core.ask::<Dev>(json!({ "path": place })).await;
    core.hear::<InterfacesChanged>(|_| true).await;
    let first = shown(&core.client).await;
    assert_eq!(
        (first.len(), &first[0]["script"], &first[0]["settings"]),
        (1, &json!("export default 1;"), &json!({ "loud": false }))
    );

    // The file of the author changed: it is another one, at once.
    write(&place, "ui/index.js", "export default 2;");
    let second = shown(&core.client).await;
    assert_eq!(second[0]["script"], "export default 2;");
    assert_ne!(second[0]["digest"], first[0]["digest"]);
    core.ask::<SetSettings>(json!({ "id": "clock", "values": { "loud": true } })).await;
    core.hear::<InterfacesChanged>(|_| true).await;
    let third = shown(&core.client).await;
    assert_eq!((&third[0]["settings"]["loud"], &third[0]["digest"]), (&json!(true), &second[0]["digest"]));
    let phone = paired(&core).await;
    assert_eq!(shown(&phone).await, third, "a device draws the same");

    // A file that is gone is the fault of that plugin only, which says so.
    fs::remove_file(place.join("ui/index.js")).unwrap();
    let broken = shown(&core.client).await;
    assert!(broken[0]["error"].as_str().unwrap().contains("index.js is missing"), "{broken:?}");
    core.stop().await;
}

#[tokio::test]
async fn an_interface_is_kept_as_its_repository_had_it() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let file = manifest("panel", panel(json!({}))).to_string();
    let files = [("boite-plugin.json", &*file), ("ui/index.js", "one"), ("ui/style.css", "a {}")];
    published(&folder, "owner/panel", &files);
    let look = json!({ "url": "https://example.com/owner/panel" });
    let preview = core.ask::<Inspect>(look.clone()).await;
    core.ask::<Add>(json!({ "previewId": preview.preview_id })).await;
    crate::core::soon("it is there", async || !shown(&core.client).await.is_empty()).await;
    // A core that starts again has it from its own folder.
    fs::remove_dir_all(folder.path().join("git")).unwrap();
    core.stop().await;
    let core = start(&folder).await;
    let all = shown(&core.client).await;
    assert_eq!((&all[0]["script"], &all[0]["style"]), (&json!("one"), &json!("a {}")));
    core.ask::<SetEnabled>(json!({ "id": "panel", "enabled": false })).await;
    assert!(shown(&core.client).await.is_empty());
    core.ask::<SetEnabled>(json!({ "id": "panel", "enabled": true })).await;
    // What is no longer what was installed is not loaded.
    let ui = folder.data().join("plugins/panel/ui");
    let script =
        fs::read_dir(&ui).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.extension().unwrap() == "js");
    fs::write(script.unwrap(), "two").unwrap();
    let altered = &shown(&core.client).await[0];
    let why = "The interface files of panel 1.0.0 are missing or altered. Reinstall panel.";
    assert_eq!((&altered["script"], &altered["error"]), (&json!(null), &json!(why)), "{altered}");

    // Without its files a repository is not one to install.
    published(&folder, "owner/panel", &[("boite-plugin.json", &*file)]);
    let refused = core.ask::<Inspect>(look).await.rejected.expect("its script is missing");
    assert_eq!(refused.field, "provides.ui.script");
    core.stop().await;
}
