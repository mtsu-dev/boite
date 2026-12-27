//! The desktop app of this machine says how far its own update is, and is asked for it from elsewhere.

use crate::core::{Core, Folder};
use api::{
    Empty,
    update::{AppChanged, AppPhase, AppWanted, Everything, GetApp, Report, ReportParams},
};
use client::Client;
use serde_json::{Value, json};

fn says(phase: &str, version: Value) -> ReportParams {
    let status = json!({ "phase": phase, "currentVersion": "2.0.0", "version": version, "channel": "nightly",
        "received": 0, "total": null, "error": null });
    ReportParams { status }
}

#[tokio::test]
async fn another_machine_asks_the_desktop_app_for_its_release() {
    let folder = Folder::new();
    let env = [("BOITE_MACHINE_NAME", "the tower".to_string())];
    let mut core = Core::start_with(&folder, env).await;
    let everything = async |core: &Core, app: &str| core.ask::<Everything>(json!({ "agents": [], "app": app })).await;
    let refused = core.client.call::<Report>(&says("idle", json!(null))).await.unwrap_err();
    assert!(refused.message.contains("desktop window only"), "{}", refused.message);
    let nobody = everything(&core, "3.0.0").await;
    assert_eq!((nobody.app, nobody.app_error.as_deref()), (None, Some("Boite is not open on the tower")));

    let (desktop, _, mut heard) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    for (wrong, why) in
        [(json!({ "phase": "late" }), "phase must be one of"), (json!({ "phase": "idle" }), "currentVersion")]
    {
        let refused = desktop.call::<Report>(&ReportParams { status: wrong }).await.unwrap_err();
        assert!(refused.message.contains(why), "{}", refused.message);
    }
    desktop.call::<Report>(&says("available", json!("3.0.0"))).await.unwrap();
    core.hear::<AppChanged>(|changed| changed.status.is_some()).await;
    let other = everything(&core, "3.0.1").await.app_error;
    assert_eq!(other.as_deref(), Some("The desktop app on the tower offers 3.0.0, not 3.0.1"));
    assert_eq!(everything(&core, "3.0.0").await.app_error, None);
    let wanted = async {
        loop {
            let told = heard.next().await.expect("the core still runs");
            if told.is::<AppWanted>() {
                break told.read::<AppWanted>().unwrap();
            }
        }
    };
    assert_eq!(wanted.await.version, "3.0.0");

    // It leaves to install, and the core with it: what it said last stays true.
    desktop.call::<Report>(&says("installing", json!("3.0.0"))).await.unwrap();
    drop(desktop);
    core.hear::<AppChanged>(|changed| {
        changed.status.as_ref().is_some_and(|status| status.phase == AppPhase::Installing)
    })
    .await;
    assert_eq!(everything(&core, "3.0.0").await.app_error, None, "that is under way");
    let (desktop, ..) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    desktop.call::<Report>(&says("current", json!(null))).await.unwrap();
    drop(desktop);
    core.hear::<AppChanged>(|changed| changed.status.is_none()).await;
    assert_eq!(core.call::<GetApp>(Empty {}).await, None);
    core.stop().await;
}

/// The window waits for no answer between two of these. One that overtook the next would stay true for good.
#[tokio::test]
async fn what_the_desktop_app_says_last_is_what_stays() {
    const TOLD: u64 = 300;
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (desktop, _, mut heard) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    for received in 1..=TOLD {
        let ReportParams { mut status } = says("downloading", json!("3.0.0"));
        status["received"] = json!(received);
        desktop.post::<Report>(&ReportParams { status }).unwrap();
    }
    let mut order = Vec::new();
    while order.len() < TOLD as usize {
        let told = heard.next().await.expect("the core still runs");
        if let Ok(AppChanged { status: Some(status) }) = told.read() {
            order.push(status.received);
        }
    }
    assert_eq!(order, Vec::from_iter(1..=TOLD));
    assert_eq!(core.call::<GetApp>(Empty {}).await.unwrap().received, TOLD);
    core.stop().await;
}
