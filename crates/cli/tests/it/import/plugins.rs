//! The plugins of the old Boite, its gateway and the pages of its agents.

use super::Before;
use crate::{
    core::{Core, Folder, soon},
    devices::Phone,
    internet::Internet,
    plugins::{
        gateway::listed,
        installs::{online, settled},
        row,
    },
};
use api::{
    Empty, panel_apps,
    plugins::Install,
    settings,
    threads::{self, List},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub(super) fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() { copy(&entry.path(), &to) } else { assert!(fs::copy(entry.path(), to).is_ok()) }
    }
}

/// The old Boite with the gateway of this machine, a page of an agent, and what was chosen for both.
async fn left(folder: &Folder, internet: &Internet, own: &(&'static str, String)) -> Before {
    let core = online(folder, internet, Some(own.clone())).await;
    core.ask::<Install>(json!({ "id": "douane" })).await;
    settled(&core, "douane").await;
    soon("the gateway runs", async || row(&core, "douane").await.unwrap()["gateway"]["status"] == "running").await;
    core.stop().await;

    let before = Before::new(folder);
    fs::write(before.folder.join("coordination-key.pem"), Phone::new().pem()).unwrap();
    for name in ["plugins", "douane"] {
        copy(&folder.data().join(name), &before.folder.join(name));
    }
    let its = |name: &str| before.folder.join(name);
    fs::write(its("plugins/douane/gateway.json"), r#"{"enabled":true}"#).unwrap();
    fs::create_dir_all(its("plugin-data/douane")).unwrap();
    fs::write(its("plugin-data/douane/notes"), "kept").unwrap();
    fs::write(its("douane/runs"), "").unwrap();
    before.keep("subscription-proxy-key", &json!("key-1"));
    before.keep("subscription-proxy-management-token", &json!("managed-4242"));
    let local = json!({ "enabled": true, "kind": "douane", "mode": "local", "baseUrl": "http://127.0.0.1:1/v1",
        "dashboardUrl": "http://127.0.0.1:1/admin/" });
    before.keep("settings", &json!({ "subscriptionProxy": local, "panelApps": true }));

    let thread = before.thread(1, 500);
    before.keep(&format!("created-by:{thread}"), &json!({ "pluginId": "clock", "pluginName": "Clock" }));
    let app = "app_00000000000000000001";
    before.keep(
        "panel-apps",
        &json!([{ "id": app, "projectId": "prj_00000000000000000001", "threadId": thread,
        "name": "Dial", "mission": "Tell the time", "pinned": true, "version": 2, "stateVersion": 3 }]),
    );
    before.keep(&format!("panel-code:{app}:1"), &json!("<i>1</i>"));
    before.keep(&format!("panel-code:{app}:2"), &json!("<b>2</b>"));
    before.keep(&format!("panel-state:{app}"), &json!({ "hours": 5 }));
    before
}

#[tokio::test(flavor = "multi_thread")]
async fn plugins_come_in_and_run_where_the_old_boite_does_not() {
    let (folders, internet) = ([Folder::new(), Folder::new(), Folder::new()], Internet::new().await);
    let own = listed(&folders[0], &internet, "1.0.0");
    let before = left(&folders[0], &internet, &own).await;
    let from = before.folder.to_str().unwrap();
    let env = || [own.clone(), ("BOITE_WEB", internet.address.clone())];

    // It takes the place of the old one: the gateway goes on by itself, with the key it knows.
    let core = Core::start_as(&folders[1], &["--import", from, "--take-identity"], env()).await;
    soon("the gateway runs", async || row(&core, "douane").await.unwrap()["gateway"]["status"] == "running").await;
    let gateway = row(&core, "douane").await.unwrap()["gateway"].clone();
    let proxy = json!(core.call::<settings::Get>(Empty {}).await)["subscriptionProxy"].clone();
    assert_eq!(proxy["mode"], "local");
    assert_eq!(proxy["baseUrl"], format!("http://127.0.0.1:{}/v1", gateway["port"]));
    let read = |name: &str| fs::read_to_string(folders[1].data().join(name)).unwrap_or_default();
    assert_eq!(
        (&*read("douane/clients"), &*read("plugin-data/douane/notes")),
        ("", "kept"),
        "the key comes, and no other is made"
    );
    let kept = "SELECT data FROM documents WHERE id = 'gateway.token'";
    let kept = folders[1].journal().query_row(kept, [], |row| row.get::<_, String>(0)).unwrap();
    assert_eq!(kept, "\"managed-4242\"");
    let key = "SELECT data ->> 'text' FROM documents WHERE id = 'gateway.key'";
    assert_eq!(folders[1].journal().query_row(key, [], |row| row.get::<_, String>(0)).unwrap(), "key-1");

    // So does what an agent keeps in the panel.
    let all = json!({ "includeArchived": true });
    soon("the conversation is here", async || !core.ask::<List>(all.clone()).await.read().unwrap().is_empty()).await;
    let thread: threads::Thread = core.ask::<List>(all).await.read().unwrap().remove(0);
    assert_eq!(thread.created_by.unwrap().plugin_name, "Clock");
    let of = |more: Value| json!({ "threadId": thread.id, "id": "app_00000000000000000001", "version": more });
    let app = core.ask::<panel_apps::Read>(of(Value::Null)).await;
    assert_eq!((&*app.html, &app.state, app.summary.state_version), ("<b>2</b>", &json!({ "hours": 5 }), 3));
    let mut back = of(json!(2));
    back["restore"] = json!(1);
    assert_eq!(core.ask::<panel_apps::Restore>(back).await.html, "<i>1</i>");
    core.stop().await;

    // Beside the old one, both would answer: they wait, and so does the gateway.
    let core = Core::start_as(&folders[2], &["--import", from], env()).await;
    let waits = row(&core, "douane").await.unwrap();
    assert_eq!((&waits["enabled"], &waits["gateway"]["status"]), (&json!(false), &json!("stopped")), "{waits}");
    let settings = json!(core.call::<settings::Get>(Empty {}).await);
    assert_ne!(settings["subscriptionProxy"]["mode"], "local");
    core.stop().await;
}
