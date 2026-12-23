//! The service of a plugin: it starts with the core, comes back when it falls, and goes with the plugin.

use super::*;
use crate::core::soon;
use api::plugins::{App, Autostart, Dev, SetEnabled, Uninstall};

/// Says that it runs in a file beside it, and stays.
const SERVICE: &str = "\
echo \"$$ $BOITE_TOKEN\" >> \"$BOITE_PLUGIN_DATA/runs\"
echo 'it listens'
exec sleep 600
";

fn runs(folder: &Folder) -> Vec<(i32, String)> {
    let told = fs::read_to_string(folder.data().join("plugin-data/clock/runs")).unwrap_or_default();
    let run = |line: &str| line.split_once(' ').map(|(pid, token)| (pid.parse().unwrap(), token.into()));
    told.lines().filter_map(run).collect()
}

fn is_alive(pid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

async fn state(core: &Core) -> Value {
    row(core, "clock").await.unwrap()["app"].clone()
}

/// Waits until it was started so many times, and gives the last.
async fn started(folder: &Folder, count: usize) -> (i32, String) {
    soon("the service starts", async || runs(folder).len() >= count).await;
    let runs = runs(folder);
    assert_eq!(runs.len(), count, "no more than that");
    runs[count - 1].clone()
}

async fn gone(pid: i32) {
    soon("it is gone", async || !is_alive(pid)).await;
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
    let (first, key) = started(&folder, 1).await;
    let app = state(&core).await;
    assert_eq!(
        (&app["kind"], &app["status"], app["pid"].is_number()),
        (&json!("service"), &json!("running"), true),
        "{app}"
    );
    as_plugin(&core, &key).await.unwrap();

    // It falls, and comes back.
    assert!(std::process::Command::new("kill").arg(first.to_string()).status().unwrap().success());
    let (second, _) = started(&folder, 2).await;
    // The core falls: the next one has one of its own, whose key is that of this core.
    core.crash().await;
    let core = start(&folder).await;
    let (third, key) = started(&folder, 3).await;
    gone(second).await;
    as_plugin(&core, &key).await.unwrap();

    // The owner stops it, starts it, and turns the plugin off and on.
    let control = |action: &str| json!({ "id": "clock", "action": action });
    let stopped = json!(core.ask::<App>(control("stop")).await);
    assert_eq!(stopped["app"]["status"], "stopped", "{stopped}");
    gone(third).await;
    core.ask::<App>(control("start")).await;
    let (fourth, _) = started(&folder, 4).await;
    core.ask::<SetEnabled>(json!({ "id": "clock", "enabled": false })).await;
    gone(fourth).await;
    core.ask::<SetEnabled>(json!({ "id": "clock", "enabled": true })).await;
    let (fifth, _) = started(&folder, 5).await;

    // One that does not start with the core.
    core.ask::<Autostart>(json!({ "id": "clock", "autostart": false })).await;
    core.stop().await;
    gone(fifth).await;
    let core = start(&folder).await;
    assert_eq!(state(&core).await["status"], "stopped");
    core.ask::<App>(control("start")).await;
    let (sixth, _) = started(&folder, 6).await;
    core.ask::<Uninstall>(json!({ "id": "clock" })).await;
    gone(sixth).await;
    core.stop().await;
}
