//! The mouse of whoever watches a tab, in pages that they look at one picture at a time.

use super::{pages::serve, start};
use crate::core::{Core, Folder, soon};
use api::{
    ThreadId,
    browser::{self, Command as Act},
    threads::{Subscribe, SubscribeParams},
};
use client::Client;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::sleep;

/// Where the button of a mouse was let go of in a page, from its left side.
const LISTENS: &str = "window.ups = []; addEventListener('mouseup', event => ups.push(Math.round(event.clientX)))";

/// Whoever looks at a tab, and the picture they have of it.
struct Viewer {
    client: Client,
    thread: ThreadId,
    page: browser::Page,
}

impl Viewer {
    async fn of(client: Client, thread_id: ThreadId, tab: &str) -> Self {
        client.call::<Subscribe>(&SubscribeParams { thread_id, channels: None }).await.unwrap();
        // A client that asks for one picture after the other waits a little between them.
        sleep(Duration::from_millis(150)).await;
        let asked = serde_json::from_value(json!({ "threadId": thread_id, "tabId": tab })).unwrap();
        match client.call::<browser::Frame>(&asked).await.unwrap() {
            browser::FrameAnswer::New(picture) => Self { client, thread: thread_id, page: picture.page },
            browser::FrameAnswer::Same { .. } => panic!("the first picture is new"),
        }
    }

    fn params(&self, frame: &str, action: &str, x: u32) -> browser::InputParams {
        let (width, height) = (self.page.width, self.page.height);
        let buttons = (action == "move").then_some(1);
        let input = json!({
            "kind": "pointer", "action": action, "buttons": buttons,
            "x": f64::from(x) / f64::from(width), "y": 0.8, "width": width, "height": height,
        });
        serde_json::from_value(json!({ "threadId": self.thread, "frameId": frame, "input": input })).unwrap()
    }

    async fn does(&self, action: &str, x: u32) {
        self.client.call::<browser::Input>(&self.params(&self.page.id, action, x)).await.unwrap();
    }
}

async fn run(core: &Core, thread: ThreadId, tab: &str, script: &str) -> Value {
    let action = json!({ "kind": "evaluate", "expression": script });
    let reply = core.ask::<Act>(json!({ "threadId": thread, "tabId": tab, "action": action })).await;
    reply.value.unwrap_or_default()
}

async fn is_let_go_of(core: &Core, thread: ThreadId, tab: &str, at: &str) {
    soon(at, async || run(core, thread, tab, "ups.join()").await == at).await;
}

/// The page would take every move after it for a drag.
#[tokio::test]
async fn a_button_is_let_go_of_whatever_becomes_of_who_holds_it() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, thread) = (format!("{}/second", serve()), core.thread(&folder).await.id);
    let open = json!({ "threadId": thread, "action": { "kind": "open", "url": site } });
    let tab = core.ask::<Act>(open.clone()).await.tab_id.unwrap();
    run(&core, thread, &tab, LISTENS).await;

    // The picture they aim at may be too old by the time their link is back.
    let viewer = Viewer::of(core.client.clone(), thread, &tab).await;
    let late = viewer.params("expired", "up", 10);
    let refused = core.client.call::<browser::Input>(&late).await.unwrap_err().message;
    assert!(refused.contains("refresh the live browser"), "{refused}");
    viewer.does("down", 100).await;
    viewer.does("move", 220).await;
    assert!(core.client.call::<browser::Input>(&late).await.unwrap().ok);
    is_let_go_of(&core, thread, &tab, "220").await;

    // They may leave with it, or before the page heard of it.
    let leaves = Viewer::of(core.another().await.0, thread, &tab).await;
    leaves.does("down", 120).await;
    drop(leaves);
    is_let_go_of(&core, thread, &tab, "220,120").await;
    let leaves = Viewer::of(core.another().await.0, thread, &tab).await;
    let busy = "setTimeout(() => { const start = Date.now(); while (Date.now() - start < 600); })";
    run(&core, thread, &tab, busy).await;
    leaves.client.post::<browser::Input>(&leaves.params(&leaves.page.id, "down", 140)).unwrap();
    sleep(Duration::from_millis(100)).await;
    drop(leaves);
    is_let_go_of(&core, thread, &tab, "220,120,140").await;

    // Or turn to another tab, which knows nothing of it.
    let viewer = Viewer::of(core.client.clone(), thread, &tab).await;
    viewer.does("down", 160).await;
    let other = core.ask::<Act>(open).await.tab_id.unwrap();
    run(&core, thread, &other, LISTENS).await;
    Viewer::of(core.client.clone(), thread, &other).await.does("up", 300).await;
    is_let_go_of(&core, thread, &tab, "220,120,140,160").await;
    assert_eq!(run(&core, thread, &other, "ups.join()").await, "");
    core.stop().await;
}
