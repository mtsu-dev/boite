//! What an administrator lets a machine run.

use crate::{
    core::{Core, Folder, script, soon},
    installs::{listed, offer, program},
    providers::describe,
};
use api::{
    Empty, Method, Refresh, ThreadId,
    desktop::{Point, Run},
    gateway::SetEnabled,
    group::Create,
    installs::{Install, Update, Updates},
    plugins::Inspect,
    policy::{self, Policy, Rule},
    providers, settings, turns,
    update::Everything,
};
use serde_json::{Value, json};
use std::fs;

async fn refused<M: Method>(core: &Core, params: Value) -> (String, Value) {
    let problem = core.refused::<M>(params).await;
    (problem.message, problem.data.unwrap_or_default())
}

#[tokio::test]
async fn the_file_of_the_administrator_says_which_agents_run() {
    let folder = Folder::new();
    let file = folder.path().join("policy.json");
    let decide = |text: &str| fs::write(&file, text).unwrap();
    let update = json!({ "update": { "args": ["update"] }, "executable": [{ "kind": "path", "value": "tool" }] });
    let profiles = json!({ "profiles": { std::env::consts::OS: update } });
    script(&folder.path().join("bin/tool"), &format!("exec '{}' \"$@\"", env!("CARGO_BIN_EXE_boite")));
    describe(&folder, "one", json!([]), profiles.clone());
    describe(&folder, "two", json!([]), profiles);
    let three = program("three");
    offer(&folder, "three", "1.0.0", &three, three.len(), json!({ "format": "binary" }));
    let at = |inside: &str| folder.path().join(inside).to_string_lossy().into_owned();
    let env = [("HOME", at("home")), ("PATH", at("bin")), ("BOITE_POLICY_FILE", at("policy.json"))];
    let mut core = Core::start_with(&folder, env).await;
    let free = core.call::<policy::Get>(Empty {}).await;
    assert_eq!((free.present, free.file, free.locked.len()), (false, at("policy.json"), 0));
    let thread = core.thread_with(&folder, "one").await;
    core.turn(thread.id, "hello").await;

    // It counts as soon as it is written, and is told as soon as somebody looks.
    decide(
        r#"{ "providers": { "allow": ["two"] }, "updates": { "agents": "off", "app": "off" }, "telemetry": false }"#,
    );
    let prompt = json!({ "threadId": thread.id, "prompt": "again" });
    let (message, data) = refused::<turns::Start>(&core, prompt.clone()).await;
    let told = at("policy.json");
    assert_eq!(message, format!("one is blocked by your organization's policy, key providers.allow in {told}"));
    let kept = json!({ "providerId": "one", "disabled": true, "policy": "providers.allow", "file": told });
    assert_eq!(data, kept);
    let Policy { locked, values, problems, .. } = core.call::<policy::Get>(Empty {}).await;
    assert_eq!(locked, [Rule::UpdatesApp, Rule::UpdatesAgents, Rule::ProvidersAllow]);
    assert_eq!(
        json!(values),
        json!({ "providers": { "allow": ["two"] }, "updates": { "agents": "off", "app": "off" } })
    );
    assert_eq!(problems.iter().map(|problem| &*problem.field).collect::<Vec<_>>(), ["telemetry"]);
    let listing = core.hear::<providers::Updated>(|event| listed(&event.0, "one")["enabled"] == false).await.0;
    assert_eq!(listed(&listing, "one")["policy"]["policy"], "providers.allow");
    assert_eq!((&listed(&listing, "two")["enabled"], &listed(&listing, "two")["policy"]), (&json!(true), &Value::Null));
    core.hear::<policy::Changed>(|event| event.0.present).await;

    // No switch and no button goes around it.
    let one = json!({ "providerId": "one", "enabled": true });
    let (message, data) = refused::<providers::SetEnabled>(&core, one).await;
    let blocked = format!("blocked by your organization's policy, key providers.allow in {told}");
    assert_eq!(message, format!("This provider (one): {blocked}"));
    assert_eq!(data, json!({ "policy": "providers.allow", "file": told }));
    assert_eq!(refused::<Install>(&core, json!({ "providerId": "three" })).await.1["policy"], "providers.allow");
    assert_eq!(refused::<Update>(&core, json!({ "providerId": "two" })).await.1["policy"], "updates.agents");
    let everything = async |what: Value| refused::<Everything>(&core, what).await.1["policy"].clone();
    assert_eq!(everything(json!({ "agents": ["two"], "app": "9.9.9" })).await, "updates.agents");
    assert_eq!(everything(json!({ "agents": [], "app": "9.9.9" })).await, "updates.app");
    assert_eq!(refused::<Updates>(&core, json!({ "refresh": true })).await.1["policy"], "updates.agents");
    let rows = core.call::<Updates>(Refresh { refresh: false }).await;
    assert_eq!(rows.iter().map(|row| (&*row.provider_id, row.checked_at)).collect::<Vec<_>>(), [("two", None)]);

    // A file that is broken allows nothing. One that is gone allows everything.
    decide("{ \"providers\"");
    assert!(core.call::<policy::Get>(Empty {}).await.failed_closed);
    assert!(refused::<turns::Start>(&core, prompt).await.0.contains("policy"));
    fs::remove_file(&file).unwrap();
    core.turn(thread.id, "again").await;
    core.stop().await;
}

#[tokio::test]
async fn what_the_administrator_decides_is_no_setting_of_the_person() {
    let folder = Folder::new();
    let file = folder.path().join("policy.json");
    let mut core = Core::start_with(&folder, [("BOITE_POLICY_FILE", file.to_string_lossy().into_owned())]).await;
    let set = |patch: Value| patch.as_object().unwrap().clone();
    let at =
        |address: &str| json!({ "enabled": true, "kind": "cliproxyapi", "baseUrl": address, "dashboardUrl": address });
    core.call::<settings::Set>(set(
        json!({ "autoInstallUpdates": true, "subscriptionProxy": at("http://127.0.0.1:9/") }),
    ))
    .await;

    // Nobody has to ask for it to count.
    let rules = json!({
        "updates": { "app": "check" }, "gateway": { "allowedBaseUrls": ["https://gw.example"] },
        "network": { "groups": false, "lan": false }, "agentDesktop": false, "plugins": { "install": false },
    });
    fs::write(&file, rules.to_string()).unwrap();
    let is_on = |settings: &settings::Settings| {
        (settings.auto_install_updates, settings.subscription_proxy.as_ref().unwrap().enabled)
    };
    core.hear::<settings::Updated>(|event| is_on(&event.0) == (false, false)).await;
    let refusals = [
        refused::<settings::Set>(&core, json!({ "listenOnLan": true })).await,
        refused::<settings::Set>(&core, json!({ "autoInstallUpdates": true })).await,
        refused::<settings::Set>(&core, json!({ "subscriptionProxy": at("https://gw.example.org") })).await,
        refused::<SetEnabled>(&core, json!({ "enabled": true })).await,
        refused::<Create>(&core, json!({ "name": "Home" })).await,
        refused::<Run>(&core, json!({ "threadId": ThreadId::new(), "command": ["true"], "cwd": "/" })).await,
        refused::<Inspect>(&core, json!({ "url": "https://example.test/plugin.git" })).await,
        refused::<Point>(&core, json!({ "threadId": ThreadId::new(), "instruction": "Click OK" })).await,
    ];
    let named = refusals.map(|(_, data)| data["policy"].as_str().unwrap().to_string());
    let gateway = "gateway.allowedBaseUrls";
    let (gate, plugins) = ("agentDesktop", "plugins.install");
    let keys = ["network.lan", "updates.app", gateway, gateway, "network.groups", gate, plugins, gate];
    assert_eq!(named, keys);

    // A client that gives back what it was told changes nothing of what the person chose.
    core.call::<settings::Set>(set(json!({ "autoInstallUpdates": false, "focusGuard": false }))).await;
    fs::remove_file(&file).unwrap();
    core.hear::<settings::Updated>(|event| is_on(&event.0) == (true, true)).await;
    core.stop().await;
}

#[tokio::test]
async fn nobody_asks_for_the_file_of_the_administrator_to_be_seen() {
    let folder = Folder::new();
    // Neither it nor its folder is there when the core starts.
    let place = folder.path().join("etc/boite");
    let file = place.join("policy.json");
    let mut core = Core::start_with(&folder, [("BOITE_POLICY_FILE", file.to_string_lossy().into_owned())]).await;
    for _ in 0..2 {
        fs::create_dir_all(&place).unwrap();
        fs::write(&file, r#"{ "agentDesktop": false }"#).unwrap();
        core.hear::<policy::Changed>(|event| event.0.locked == [Rule::AgentDesktop]).await;
        fs::write(place.join("next"), r#"{ "agentBrowser": false }"#).unwrap();
        fs::rename(place.join("next"), &file).unwrap();
        core.hear::<policy::Changed>(|event| event.0.locked == [Rule::AgentBrowser]).await;
        fs::remove_dir_all(folder.path().join("etc")).unwrap();
        core.hear::<policy::Changed>(|event| !event.0.present).await;
    }
    core.stop().await;
}

/// The system tells of the link only, not of what it leads to.
#[cfg(unix)]
#[tokio::test]
async fn a_file_behind_a_link_counts_within_half_a_minute() {
    let folder = Folder::new();
    let [file, link] = ["kept/policy.json", "etc/policy.json"].map(|name| folder.path().join(name));
    for place in [&file, &link] {
        fs::create_dir_all(place.parent().unwrap()).unwrap();
    }
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_POLICY_FILE", link.to_string_lossy().into_owned())]).await;
    fs::write(&file, r#"{ "agentDesktop": false }"#).unwrap();
    core.hear::<policy::Changed>(|event| event.0.locked == [Rule::AgentDesktop]).await;
    core.stop().await;
}

#[tokio::test]
async fn what_could_not_follow_from_the_file_does_once_it_can() {
    let folder = Folder::new();
    let file = folder.path().join("policy.json");
    let mut core = Core::start_with(&folder, [("BOITE_POLICY_FILE", file.to_string_lossy().into_owned())]).await;
    let journal = folder.journal();
    journal.execute_batch("ALTER TABLE contact_chat_wakes RENAME TO set_aside").unwrap();
    fs::write(&file, r#"{ "agentDesktop": false }"#).unwrap();
    soon("a step fails", async || core.attempt::<policy::Get>(json!({})).await.is_err()).await;
    let run = json!({ "threadId": ThreadId::new(), "command": ["true"], "cwd": "/" });
    assert_eq!(refused::<Run>(&core, run).await.1["policy"], "agentDesktop", "it is in force all the same");
    journal.execute_batch("ALTER TABLE set_aside RENAME TO contact_chat_wakes").unwrap();
    core.hear::<policy::Changed>(|event| event.0.locked == [Rule::AgentDesktop]).await;
    core.stop().await;
}
