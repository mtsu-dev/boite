//! The views of the desktop app as a browser: it carries the orders to them and what they say back. Each has one
//! session, the agent's, so nobody has one of their own on it, and the app answers only what a view of it can do.

use crate::{
    chrome::{About, Chrome, NOWHERE, Named, STARTS_WITHIN, Target, Told},
    screen::Picture,
    tab::Tab,
    wire::{Session, Wire},
};
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};
use tokio::{sync::mpsc::UnboundedSender, time::timeout};

/// How many cookies the app takes at a time.
const COOKIES: usize = 1000;

impl Chrome {
    /// The views of one profile. What it orders comes out of the channel, and what they answer goes in by
    /// [`heard`](Self::heard).
    pub fn hosted(orders: UnboundedSender<String>, told: UnboundedSender<Told>) -> Arc<Self> {
        let (root, events) = Wire::new(orders).session("");
        let chrome = Arc::new(Self::of(root, None, told));
        host::task::spawn(chrome.clone().follow(events));
        chrome
    }

    /// Waits for the app to answer at all, and asks to be told of the windows that pages open.
    pub async fn greet(&self) -> Result<()> {
        let answer = timeout(STARTS_WITHIN, self.root.wait::<Value>("Browser.getVersion", json!({}))).await;
        answer.context("it does not answer")??;
        self.root.order("Target.setDiscoverTargets", json!({ "discover": true })).await
    }

    pub fn is_hosted(&self) -> bool {
        self.driven.is_none()
    }

    pub fn heard(&self, said: &str) {
        self.root.hear(said);
    }

    /// The app shows its views no more.
    pub fn let_go(&self) {
        self.root.close();
    }

    /// Gives the cookies that the app does not have. One it has is newer.
    pub async fn give_missing(&self, kept: Vec<Value>) -> Result<()> {
        let name = |cookie: &Value| {
            let part = |name: &str| cookie[name].as_str().unwrap_or_default().to_string();
            (part("name"), part("domain"), cookie["path"].as_str().unwrap_or("/").to_string())
        };
        let held: HashSet<_> = self.cookies().await?.iter().map(name).collect();
        let missing: Vec<_> = kept.into_iter().filter(|cookie| !held.contains(&name(cookie))).collect();
        for some in missing.chunks(COOKIES) {
            self.give_cookies(some).await?;
        }
        Ok(())
    }

    /// A view that the app shows, by its number.
    async fn take(&self, target: String) -> Result<Arc<Tab>> {
        let session = self.enter(&target).await?;
        let tree: Value = session.ask("Page.getFrameTree", json!({})).await?;
        let frame = tree["frameTree"]["frame"]["id"].as_str().context("the view has no page")?.to_string();
        let tab = Tab::attach(&self.root, &session.id, &target, Some(frame), None, self.told.clone());
        self.tabs.send_modify(|tabs| drop(tabs.insert(target, tab.clone())));
        Ok(tab)
    }

    async fn enter(&self, target: &str) -> Result<Session> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Attached {
            session_id: String,
        }
        let asked = json!({ "targetId": target, "flatten": true });
        let Attached { session_id } = self.root.ask("Target.attachToTarget", asked).await?;
        Ok(self.root.sibling(&session_id).0)
    }

    pub(crate) async fn open_view(&self) -> Result<Arc<Tab>> {
        let made: Named = self.root.ask("Target.createTarget", json!({ "url": NOWHERE })).await?;
        self.take(made.target_id).await
    }

    /// A view of its own for a room, apart from every tab.
    pub(crate) async fn room_view(&self, context: &str) -> Result<Session> {
        let asked = json!({ "url": NOWHERE, "browserContextId": context });
        let made: Named = self.root.ask("Target.createTarget", asked).await?;
        self.enter(&made.target_id).await
    }

    /// A page opened a window, which the app shows in a view already.
    pub(crate) fn window(self: &Arc<Self>, target: Target) {
        let Some(by) = target.opener_id.as_ref().and_then(|opener| self.tab(opener)) else { return };
        if self.tab(&target.target_id).is_some() {
            return;
        }
        let (chrome, joins) = (self.clone(), self.joins());
        host::task::spawn(async move {
            // One that closes itself at once is no tab.
            let Ok(tab) = chrome.take(target.target_id.clone()).await else { return };
            // It may have gone on before it was known, and nobody tells that twice.
            let now: Result<About> = chrome.root.ask("Target.getTargetInfo", json!({ "targetId": tab.id })).await;
            let now = now.map_or(target, |now| now.target_info);
            // What was said since is newer than this answer, and is not said twice either.
            tab.change(|page| {
                if page.url.is_empty() || page.url == NOWHERE {
                    page.url = now.url;
                }
                if page.title.is_empty() {
                    page.title = now.title;
                }
                true
            });
            tab.read_title();
            chrome.told.send(Told::Opened { by, tab, joins }).ok();
        });
    }
}

impl Tab {
    /// What a view of the app shows now, no wider than asked, as it cannot be watched.
    pub async fn still(&self, widest: Option<u32>, quality: u32) -> Result<Picture> {
        #[derive(Deserialize)]
        struct Taken {
            data: String,
        }
        #[derive(Deserialize)]
        struct View {
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            /// What one pixel of the screen measures in the page.
            scale: f64,
        }
        self.wake().await?;
        let View { x, y, width, height, scale } = self.main().call("view", &[]).await?;
        let mut asked = json!({ "format": "jpeg", "quality": quality, "captureBeyondViewport": false });
        if let Some(widest) = widest.map(f64::from).filter(|widest| width / scale > *widest) {
            asked["clip"] = json!({ "x": x, "y": y, "width": width, "height": height, "scale": widest / width });
        }
        let Taken { data } = self.session.ask("Page.captureScreenshot", asked).await?;
        Ok(Picture::still(STANDARD.decode(data)?, width as u32, height as u32))
    }
}
