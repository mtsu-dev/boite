//! What a person changed of the routines, triggers, MCP servers and plugins in the Boite before this one, while they went
//! back to it. They did something else here before, and it is the last that counts.

use super::{
    Before,
    kept::a_mochi,
    next::{MINUTE, all_here},
    plugins::copy,
    since_mochis::hourly,
};
use crate::{
    core::{Core, Folder, soon},
    devices::hex,
    internet::Internet,
    mochis::snapshot,
    mochis_triggers::send,
    plugins::{
        gateway::listed,
        installs::{online, settled},
        row,
    },
};
use api::{Empty, Time, mcp, plugins, remote, routines, triggers};
use serde_json::{Value, json};
use std::fs;

const SECRETS: [&str; 3] = ["mochi-trigger-secrets.json", "mochi-remote-secrets.json", "mcp-secrets.json"];

fn id_of(kind: &str, number: usize) -> String {
    if kind == "server" { format!("server-{number}") } else { format!("agt_{kind}_{number:020}") }
}

fn server(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "enabled": true, "scope": "global", "projectIds": [], "transport": "http",
        "url": "https://site.example/mcp", "env": {}, "headers": {}, "envKeys": [], "headerKeys": [],
        "secretEnvKeys": [], "secretHeaderKeys": ["X-Key"] })
}

fn thing(mochi: &str, kind: &str, name: &str) -> Value {
    let mut thing = match kind {
        "routine" => hourly(mochi, Time::now().0 + 60 * MINUTE),
        "trigger" => json!({ "agentId": mochi, "prompt": "Somebody rang.", "enabled": true, "cooldownSeconds": 1,
            "source": { "kind": "webhook" }, "hasSecret": true, "lastFiredAt": null }),
        _ => json!({ "agentId": mochi, "enabled": true, "notify": { "url": null, "hasHeader": false, "onReply": true },
            "lastCall": null, "lastNotice": null, "hasToken": true }),
    };
    thing["name"] = json!(name);
    thing
}

impl Before {
    /// All that there is of one kind, by number and name.
    fn has(&self, mochi: &str, kind: &str, all: &[(usize, &str)]) {
        if kind == "server" {
            let all = all.iter().map(|(number, name)| server(&id_of(kind, *number), name)).collect::<Vec<_>>();
            return self.change("mcp:servers", &json!(all));
        }
        self.db.execute("DELETE FROM agent_entities WHERE kind = ?1", [kind]).unwrap();
        for (number, name) in all {
            let id = id_of(kind, *number);
            let mut thing = thing(mochi, kind, name);
            match kind {
                "trigger" => thing["webhookPath"] = json!(format!("/hooks/mochi/{id}")),
                "remote" => thing["endpointPath"] = json!(format!("/mcp/mochi/{id}")),
                _ => {}
            }
            self.entity(kind, &id, thing);
        }
    }

    /// What opens each of them.
    fn opens(&self, word: &str) {
        let of = |kind: &str, what: &Value| {
            let all = (1..=5).map(|number| (id_of(kind, number), what.clone()));
            Value::Object(all.collect()).to_string()
        };
        let trigger = json!(format!("the {word} secret of a webhook"));
        let remote = json!({ "token": format!("the {word} token"), "notifyHeader": null });
        let server = json!({ "env": {}, "headers": { "X-Key": format!("the {word} key") } });
        let all = [of("trigger", &trigger), of("remote", &remote), of("server", &server)];
        SECRETS.iter().zip(all).for_each(|(file, all)| fs::write(self.folder.join(file), all).unwrap());
    }
}

/// Those of one kind that are here, by number and name.
async fn shown(core: &Core, kind: &str) -> Vec<(usize, String)> {
    let all = match kind {
        "server" => json!(core.call::<mcp::List>(Empty {}).await.servers),
        "routine" => json!(snapshot(core).await.routines),
        "trigger" => json!(snapshot(core).await.triggers),
        _ => json!(snapshot(core).await.remote_accesses),
    };
    let number = |one: &Value| (1..=5).find(|number| one["id"] == json!(id_of(kind, *number))).unwrap();
    let mut all: Vec<_> =
        all.as_array().unwrap().iter().map(|one| (number(one), one["name"].as_str().unwrap().into())).collect();
    all.sort();
    all
}

async fn rename(core: &Core, kind: &str, number: usize, name: &str) {
    let (id, shown) = (id_of(kind, number), snapshot(core).await);
    let asked = |revision: u64, value: Value| json!({ "id": id_of(kind, number), "expectedRevision": revision, "value": value });
    match kind {
        "server" => {
            let mut server = server(&id, name);
            server.as_object_mut().unwrap().retain(|key, _| !key.ends_with("Keys"));
            drop(core.ask::<mcp::Save>(server).await);
        }
        "routine" => {
            let one = shown.routines.iter().find(|one| one.id.to_string() == id).unwrap();
            drop(core.ask::<routines::Save>(asked(one.revision, json!({ "name": name }))).await);
        }
        "trigger" => {
            let one = shown.triggers.iter().find(|one| one.id.to_string() == id).unwrap();
            let mut value = json!(one.own);
            value["name"] = json!(name);
            drop(core.ask::<triggers::Save>(asked(one.revision, value)).await);
        }
        _ => {
            let one = shown.remote_accesses.iter().find(|one| one.id.to_string() == id).unwrap();
            let value =
                json!({ "agentId": one.agent_id, "name": name, "enabled": true, "notifyUrl": null, "onReply": true });
            drop(core.ask::<remote::Save>(asked(one.revision, value)).await);
        }
    }
}

async fn remove(core: &Core, kind: &str, number: usize) {
    let id = id_of(kind, number);
    match kind {
        "server" => drop(core.ask::<mcp::Remove>(json!({ "id": id })).await),
        "routine" => drop(core.ask::<routines::Remove>(json!({ "routineId": id })).await),
        "trigger" => drop(core.ask::<triggers::Remove>(json!({ "triggerId": id })).await),
        _ => drop(core.ask::<remote::Remove>(json!({ "accessId": id })).await),
    }
}

fn named(all: &[(usize, &str)]) -> Vec<(usize, String)> {
    all.iter().map(|(number, name)| (*number, (*name).to_string())).collect()
}

/// Five of one kind: changed in both, gone there, left alone there, removed here, and removed here but changed there.
async fn the_last_word_counts(kind: &str) {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let id = a_mochi(&before, before.thread(1, 900));
    before.change("settings", &json!({ "remoteAccess": true }));
    before.opens("first");
    before.has(&id, kind, &[(1, "One"), (2, "Two"), (3, "Three"), (4, "Four"), (5, "Five")]);
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(shown(&core, kind).await.len(), 5);
    for (number, name) in [(1, "One here"), (2, "Two here"), (3, "Three here")] {
        rename(&core, kind, number, name).await;
    }
    remove(&core, kind, 4).await;
    remove(&core, kind, 5).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    before.has(&id, kind, &[(1, "One there"), (3, "Three"), (4, "Four"), (5, "Five there")]);
    before.left();
    let core = Core::start(&folder).await;
    assert_eq!(shown(&core, kind).await, named(&[(1, "One there"), (3, "Three here"), (5, "Five there")]));
    rename(&core, kind, 1, "One again").await;
    core.stop().await;

    Before::reopened(&folder).ran();
    let core = Core::start(&folder).await;
    let still = [(1, "One again"), (3, "Three here"), (5, "Five there")];
    assert_eq!(shown(&core, kind).await, named(&still), "nothing moved there since");
    core.stop().await;
}

#[tokio::test]
async fn a_routine_is_what_was_last_made_of_it() {
    the_last_word_counts("routine").await;
}

#[tokio::test]
async fn a_trigger_is_what_was_last_made_of_it() {
    the_last_word_counts("trigger").await;
}

#[tokio::test]
async fn a_remote_access_is_what_was_last_made_of_it() {
    the_last_word_counts("remote").await;
}

#[tokio::test]
async fn an_mcp_server_is_what_was_last_made_of_it() {
    the_last_word_counts("server").await;
}

/// A service, an outside agent and a server were given another key there, and nothing else of them changed.
#[tokio::test]
async fn a_key_that_changed_there_opens_it_here() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let id = a_mochi(&before, before.thread(1, 900));
    before.opens("first");
    ["trigger", "remote", "server"].iter().for_each(|kind| before.has(&id, kind, &[(1, "One")]));
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;

    let before = Before::reopened(&folder);
    before.opens("second");
    before.ran();
    let core = Core::start(&folder).await;
    let trigger = snapshot(&core).await.triggers.remove(0);
    let ring = |secret: &str| send(&core, &trigger, &[&format!("Authorization: Bearer {secret}")], "{}").0;
    assert_eq!([ring("the first secret of a webhook"), ring("the second secret of a webhook")], [401, 202]);
    let kept = || fs::read_to_string(folder.data().join("mcp.json")).unwrap();
    let is_kept = |word: &str| [hex(format!("the {word} token").as_bytes()), format!("the {word} key")];
    assert!(is_kept("second").iter().all(|key| kept().contains(key)));
    assert!(!is_kept("first").iter().any(|key| kept().contains(key)));
    let rotated = core.ask::<triggers::Rotate>(json!({ "triggerId": trigger.id })).await.secret;
    core.stop().await;

    Before::reopened(&folder).ran();
    let core = Core::start(&folder).await;
    let ring = |secret: &str| send(&core, &trigger, &[&format!("Authorization: Bearer {secret}")], "{}").0;
    assert_eq!(ring("the second secret of a webhook"), 401, "it was changed here since");
    assert_ne!(ring(&rotated), 401);
    core.stop().await;
}

/// Whether a plugin is on, and whether its gateway runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_does_what_was_last_chosen_for_it() {
    let (folders, internet) = ([Folder::new(), Folder::new()], Internet::new().await);
    let own = listed(&folders[0], &internet, "1.0.0");
    let core = online(&folders[0], &internet, Some(own.clone())).await;
    core.ask::<plugins::Install>(json!({ "id": "douane" })).await;
    settled(&core, "douane").await;
    core.stop().await;
    let folder = &folders[1];
    copy(&folders[0].data().join("plugins"), &folder.data().join("plugins"));
    let gateway = folder.data().join("plugins/douane/gateway.json");
    fs::write(&gateway, r#"{"enabled":true}"#).unwrap();
    let before = Before::in_place(folder);
    before.thread(1, 900);
    before.keep("plugin-grants:douane", &json!([]));
    before.left();
    let start = async || Core::start_with(folder, [own.clone(), ("BOITE_WEB", internet.address.clone())]).await;
    let is = async |core: &Core, enabled: bool, status: &str| {
        soon("the plugin is as it was last chosen", async || {
            let row = row(core, "douane").await.unwrap();
            row["enabled"] == enabled && row["gateway"]["status"] == status
        })
        .await;
    };
    let core = start().await;
    is(&core, true, "running").await;
    core.stop().await;

    let before = Before::reopened(folder);
    before.keep("plugin-off:douane", &json!(true));
    before.left();
    let core = start().await;
    is(&core, false, "stopped").await;
    core.ask::<plugins::SetEnabled>(json!({ "id": "douane", "enabled": true })).await;
    is(&core, true, "running").await;
    core.stop().await;

    Before::reopened(folder).ran();
    let core = start().await;
    is(&core, true, "running").await;
    core.stop().await;

    fs::write(&gateway, r#"{"enabled":false}"#).unwrap();
    Before::reopened(folder).ran();
    let core = start().await;
    is(&core, true, "stopped").await;
    core.stop().await;
}
