//! The service of a plugin: it starts with the core, comes back when it falls, and goes with the plugin.

use super::*;
use crate::core::{runs, soon};
#[cfg(unix)]
use crate::internet::Internet;
use api::plugins::{App, Autostart, Dev, SetEnabled, Uninstall};
#[cfg(unix)]
use std::time::{Duration, Instant};

/// Says that it runs in a file beside it, and stays until it is told to fall.
const SERVICE: &str = "\
echo \"$BOITE_TOKEN\" >> \"$BOITE_PLUGIN_DATA/runs\"
echo 'it listens'
while [ ! -e \"$BOITE_PLUGIN_DATA/falls\" ]; do sleep 0.05; done
rm \"$BOITE_PLUGIN_DATA/falls\"
exit 1
";

async fn state(core: &Core) -> Value {
    row(core, "clock").await.unwrap()["app"].clone()
}

/// Waits until it was started so many times, and gives the process and the token of the last.
async fn started(core: &Core, folder: &Folder, count: usize) -> (u32, String) {
    let file = folder.data().join("plugin-data/clock/runs");
    let tokens = || fs::read_to_string(&file).unwrap_or_default().lines().map(String::from).collect::<Vec<_>>();
    soon("the service starts", async || tokens().len() >= count && state(core).await["pid"].is_number()).await;
    assert_eq!(tokens().len(), count, "no more than that");
    (state(core).await["pid"].as_u64().unwrap() as u32, tokens()[count - 1].clone())
}

async fn gone(pid: u32) {
    soon("it is gone", async || !runs(pid)).await;
}

#[tokio::test]
async fn a_service_runs_as_long_as_its_plugin_does() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let provides = json!({ "service": {} });
    let place = written(
        &folder,
        "clock",
        json!({ "runtime": "bun", "executable": "clock", "permissions": ["threads.read"], "provides": provides }),
    );
    write(&place, "clock.js", SERVICE);
    core.ask::<Dev>(json!({ "path": place })).await;
    let (first, key) = started(&core, &folder, 1).await;
    let app = state(&core).await;
    assert_eq!(
        (&app["kind"], &app["status"], app["pid"].is_number()),
        (&json!("service"), &json!("running"), true),
        "{app}"
    );
    as_plugin(&core, &key).await.unwrap();

    // It falls, and comes back.
    write(&folder.data(), "plugin-data/clock/falls", "");
    let (second, _) = started(&core, &folder, 2).await;
    gone(first).await;
    // The core falls: the next one has one of its own, whose key is that of this core.
    core.crash().await;
    let core = start(&folder).await;
    let (third, key) = started(&core, &folder, 3).await;
    gone(second).await;
    as_plugin(&core, &key).await.unwrap();

    // The owner stops it, starts it, and turns the plugin off and on.
    let control = |action: &str| json!({ "id": "clock", "action": action });
    let stopped = json!(core.ask::<App>(control("stop")).await);
    assert_eq!(stopped["app"]["status"], "stopped", "{stopped}");
    gone(third).await;
    core.ask::<App>(control("start")).await;
    let (fourth, _) = started(&core, &folder, 4).await;
    core.ask::<SetEnabled>(json!({ "id": "clock", "enabled": false })).await;
    gone(fourth).await;
    core.ask::<SetEnabled>(json!({ "id": "clock", "enabled": true })).await;
    let (fifth, _) = started(&core, &folder, 5).await;

    // One that does not start with the core.
    core.ask::<Autostart>(json!({ "id": "clock", "autostart": false })).await;
    core.stop().await;
    gone(fifth).await;
    let core = start(&folder).await;
    assert_eq!(state(&core).await["status"], "stopped");
    core.ask::<App>(control("start")).await;
    let (sixth, _) = started(&core, &folder, 6).await;
    core.ask::<Uninstall>(json!({ "id": "clock" })).await;
    gone(sixth).await;
    core.stop().await;
}

#[tokio::test]
async fn a_service_that_gave_up_can_be_stopped() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let service = json!({ "runtime": "bun", "executable": "clock", "permissions": [], "provides": { "service": {} } });
    let place = written(&folder, "clock", service);
    write(&place, "clock.js", SERVICE);
    core.ask::<Dev>(json!({ "path": place })).await;
    started(&core, &folder, 1).await;
    let control = |action: &str| json!({ "id": "clock", "action": action });
    core.ask::<App>(control("stop")).await;
    // Nothing can start it any more.
    fs::remove_file(bun(&folder).1).unwrap();
    core.ask::<App>(control("start")).await;
    soon("it gives up", async || state(&core).await["status"] == "crashed").await;
    let why = state(&core).await["error"].to_string();
    assert!(why.contains("clock could not start: "), "{why}");
    let stopped = json!(core.ask::<App>(control("stop")).await)["app"].clone();
    assert_eq!((&stopped["status"], &stopped["error"]), (&json!("stopped"), &Value::Null), "{stopped}");
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_service_runs_offline_with_the_bun_of_the_boite_before() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let names = ["bun-linux-x64-baseline", "bun-linux-aarch64", "bun-darwin-x64", "bun-darwin-aarch64"];
    // One that a core stopped in the middle of is no Bun.
    for (version, name) in ["1.0.0", ".bench"].iter().flat_map(|version| names.map(|name| (version, name))) {
        let place = folder.data().join("tools/bun").join(version).join(name);
        fs::create_dir_all(&place).unwrap();
        if *version == "1.0.0" { drop(bun_at(&place.join("bun"))) } else { write(&place, "bun", "half of it") }
    }
    let core = internet.core(&folder).await;
    let service = json!({ "runtime": "bun", "executable": "clock", "permissions": [], "provides": { "service": {} } });
    let place = written(&folder, "clock", service);
    write(&place, "clock.js", SERVICE);
    core.ask::<Dev>(json!({ "path": place })).await;
    let (first, _) = started(&core, &folder, 1).await;

    // It does not wait for the download again each time something starts.
    write(&folder.data(), "plugin-data/clock/falls", "");
    started(&core, &folder, 2).await;
    gone(first).await;
    let package: Value = serde_json::from_str(include_str!("../../../../../package.json")).unwrap();
    let release = package["packageManager"].as_str().unwrap().replace('@', "-v");
    let tries = names
        .map(|name| internet.asked(&format!("github.com/oven-sh/bun/releases/download/{release}/{name}.zip")).len());
    assert_eq!(tries.iter().sum::<usize>(), 1, "{tries:?}");
    core.stop().await;

    // Where nothing answers, it does not wait for the tries of a download, which take half a minute.
    let since = Instant::now();
    let core = Core::start_with(&folder, []).await;
    started(&core, &folder, 3).await;
    assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
    core.stop().await;
}
