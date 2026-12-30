//! What is done in a tab. An action is data, one function runs it, and it returns once the page has taken it: when it
//! no longer changes, or when the page it leads to is there.

use crate::{
    go::MOVES_WITHIN,
    kit::moved,
    net,
    tab::{Page, Tab},
};
use anyhow::{Result, anyhow, bail};
use api::browser::{Acted, Action, Click, Property, Reply, Screenshot, Sizing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

/// A page is at rest when it has not changed for as long as this.
const QUIET: Duration = Duration::from_millis(100);
/// How long a page that never rests is waited for.
const RESTS_WITHIN: Duration = Duration::from_secs(1);
/// A request that is older is not the answer to what was just done.
pub const YOUNG: Duration = Duration::from_millis(1500);

/// Runs one action in a tab. Those that are not of one page, such as opening a tab, are for whoever holds the browser.
pub async fn act(tab: &Arc<Tab>, action: &Action) -> Result<Reply> {
    let read = |value: Value| Ok(Reply { value: Some(value), ..Reply::default() });
    let _acts = tab.acts();
    match action {
        Action::Snapshot(look) => read(tab.snapshot(look).await?),
        Action::Get { what, selector, name } => {
            let target = selector.as_deref().unwrap_or_default();
            if *what == Property::Count && !target.starts_with("text=") {
                let counts = tab.holders(target).await?.into_iter().map(|(_, count)| count);
                return read(counts.sum::<usize>().into());
            }
            let frame = tab.frame_of(target).await?;
            read(frame.call("get", &[json!(what), json!(selector), json!(name)]).await?)
        }
        Action::Evaluate { expression } => {
            let value = tab.given(expression).await.map_err(|error| {
                if moved(&error) { anyhow!("the page moved before the script ended") } else { error }
            })?;
            Ok(Reply { value, ..Reply::default() })
        }
        Action::Screenshot => Ok(Reply { screenshot: Some(tab.picture().await?), ..Reply::default() }),
        Action::Diagnostics { clear } => {
            let page = tab.page();
            let told = json!({ "entries": page.complaints, "dropped": page.dropped, "history": page.past });
            drop(page);
            if *clear {
                tab.page.send_modify(|page| {
                    (page.complaints, page.past, page.dropped) = Default::default();
                });
            }
            read(told)
        }
        Action::Network { filter } => {
            let started = !tab.page().listed;
            if started {
                tab.list_calls(true);
            }
            read(json!({ "capturing": true, "started": started, "calls": tab.page().calls.told(filter.as_deref()) }))
        }
        Action::NetworkDetail { .. } if !tab.page().listed => {
            bail!("network capture is off in this tab; browser network starts it")
        }
        Action::NetworkDetail { call_id } => read(json!(net::detail(tab, call_id).await?)),
        Action::NetworkStop => {
            tab.list_calls(false);
            read(json!({ "capturing": false }))
        }
        Action::Dialog { decision, text } => read(tab.decides(*decision, text.as_ref())),
        Action::Navigate { url } => tab.arrive(url, false).await,
        Action::Open { url, manual, .. } => tab.arrive(url, *manual).await,
        _ => {
            let (before, asked) = {
                let page = tab.page();
                let before = Before { document: page.document, url: page.url.clone(), dialogs: page.dialogs_raised };
                (before, page.asks.as_ref().map(|asks| asks.request.id.clone()))
            };
            let followed: Option<String> = match target(action) {
                Some(target) => tab.frame_of(target).await?.call("check", &[target.into()]).await?,
                None => None,
            };
            let mut done = perform(tab, action).await?;
            done.note = followed.into_iter().chain(done.note).reduce(|followed, note| followed + "; " + &note);
            // A window that closes itself on a click did what it was to do.
            if tab.page().lost.is_some() {
                return read(json!({ "ok": true }));
            }
            let loading = tokio::select! {
                rests = tab.rest(before.document) => !rests?,
                // Nothing more comes before somebody answers.
                _ = tab.asks_after(asked) => false,
            };
            if matches!(action, Action::History { .. }) && !loading {
                done.note = tab.checked().await;
            }
            let mut told = json!(tab.after(&before, done, loading).await);
            // It was asked for by its name.
            if let Action::Preset { preset, orientation } = action {
                let (width, height) = preset.size(*orientation);
                (told["width"], told["height"]) = (width.into(), height.into());
            }
            read(told)
        }
    }
}

/// Where the page was before an action, and how many questions it had asked.
struct Before {
    document: u64,
    url: String,
    dialogs: usize,
}

/// What an action has to say beside where the page is now.
#[derive(Default)]
struct Done {
    value: Option<Value>,
    note: Option<String>,
}

/// The element that an action is done to.
fn target(action: &Action) -> Option<&str> {
    match action {
        Action::Click(Click { selector, .. })
        | Action::Hover { selector }
        | Action::Focus { selector }
        | Action::Check { selector, .. }
        | Action::Uncheck { selector, .. }
        | Action::Scrollintoview { selector }
        | Action::Fill { selector, .. }
        | Action::Type { selector, .. }
        | Action::Select { selector, .. } => Some(selector),
        Action::Scroll { selector, .. } => selector.as_deref(),
        _ => None,
    }
}

async fn perform(tab: &Arc<Tab>, action: &Action) -> Result<Done> {
    let mut done = Done::default();
    match action {
        Action::History { direction } => tab.travel(*direction).await?,
        Action::Click(click) => {
            let command = if click.count == Some(2) { "dblclick" } else { "click" };
            done.note = tab.click_on(click, command).await?;
        }
        Action::Hover { selector } => tab.hover(selector).await?,
        Action::Check { selector, force } => done.note = tab.tick(selector, *force, true).await?,
        Action::Uncheck { selector, force } => done.note = tab.tick(selector, *force, false).await?,
        Action::Focus { selector } => tab.frame_of(selector).await?.call("focus", &[json!(selector)]).await?,
        Action::Scrollintoview { selector } => tab.frame_of(selector).await?.call("reveal", &[json!(selector)]).await?,
        Action::Fill { selector, text } => done.note = tab.write(selector, text, true).await?,
        Action::Type { selector, text } => done.note = tab.write(selector, text, false).await?,
        Action::Select { selector, values } => {
            let (picked, note) = tab.select(selector, values).await?;
            (done.value, done.note) = (Some(json!(picked)), note);
        }
        Action::Press { key } => tab.press(key).await?,
        Action::Scroll { x, y, selector } => {
            let frame = tab.frame_of(selector.as_deref().unwrap_or_default()).await?;
            done.value = Some(frame.call("scroll", &[json!(x), json!(y), json!(selector)]).await?);
        }
        Action::Wait(wait) => tab.wait(wait).await?,
        Action::Resize { .. } | Action::Preset { .. } | Action::ResetViewport => {
            match action {
                Action::Resize { width, height } => tab.resize(Some((*width, *height)), Sizing::Pinned, false).await?,
                Action::Preset { preset, orientation } => {
                    tab.resize(Some(preset.size(*orientation)), Sizing::Pinned, false).await?;
                }
                _ => tab.give_back().await?,
            }
            // One that a script holds takes it later.
            let _ = tab.main().call::<()>("sized", &[]).await;
        }
        Action::Appearance { color_scheme } => {
            tab.color(*color_scheme).await?;
        }
        Action::Status
        | Action::Profiles
        | Action::ProfileAdd { .. }
        | Action::ProfileSwitch { .. }
        | Action::Open { .. }
        | Action::Navigate { .. }
        | Action::Activate
        | Action::Show
        | Action::Close { .. }
        | Action::Snapshot(_)
        | Action::Get { .. }
        | Action::Dialog { .. }
        | Action::Evaluate { .. }
        | Action::Screenshot
        | Action::Diagnostics { .. }
        | Action::Network { .. }
        | Action::NetworkDetail { .. }
        | Action::NetworkStop
        | Action::Downloads
        | Action::DownloadWait { .. }
        | Action::DownloadRead { .. }
        | Action::DownloadDiscard { .. }
        | Action::RecordingStart { .. }
        | Action::RecordingStop
        | Action::RecordingRead { .. }
        | Action::RecordingDiscard { .. }
        | Action::Recipes
        | Action::RecipeGet { .. }
        | Action::RecipeSave { .. }
        | Action::RecipeDelete { .. }
        | Action::RecipeResult { .. }
        | Action::Passkey { .. }
        | Action::Script(_)
        | Action::Unknown => bail!("this is not done in a page"),
    }
    Ok(done)
}

impl Tab {
    /// Returns when the page is at rest. `false` says that it is still on its way to another, after `document`.
    pub(crate) async fn rest(&self, document: u64) -> Result<bool> {
        self.settle().await;
        let moves = |page: &Page| page.starting || page.document != document;
        if moves(&self.page()) {
            if !self.until(Instant::now() + MOVES_WITHIN, |page| page.ready && !page.starting).await? {
                return Ok(false);
            }
            self.settle().await;
        }
        if self.page().calls.busy(YOUNG) {
            self.until(Instant::now() + RESTS_WITHIN, |page| !page.calls.busy(YOUNG)).await?;
            self.settle().await;
        }
        Ok(true)
    }

    async fn settle(&self) {
        let asked = [json!(QUIET.as_millis()), json!(RESTS_WITHIN.as_millis())];
        // A page that moves meanwhile, or that a script holds, does not answer. Its events say the rest.
        let _ = timeout(RESTS_WITHIN * 2, self.main().call::<bool>("settled", &asked)).await;
    }

    async fn after(&self, before: &Before, done: Done, loading: bool) -> Acted {
        // Its title comes to the browser by another way, a moment later.
        let title: Option<String> = self.main().call("get", &[json!("title")]).await.ok();
        let page = self.page();
        let navigated = page.document != before.document;
        let is_elsewhere = navigated || page.url != before.url;
        let refused = page.http_error.filter(|_| navigated).map(|status| format!("the server answered {status}"));
        Acted {
            ok: true,
            url: is_elsewhere.then(|| page.url.clone()),
            title: title.filter(|_| is_elsewhere),
            navigated,
            loading,
            note: done.note.or(refused),
            dialogs: page.dialogs_since(before.dialogs),
            value: done.value,
        }
    }

    /// The page as a person sees it, a pixel for each of its own.
    async fn picture(&self) -> Result<Screenshot> {
        #[derive(Deserialize)]
        struct Taken {
            data: String,
        }
        #[derive(Deserialize, Serialize)]
        struct View {
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            scale: f64,
        }
        let taken = async |asked| self.session.ask::<Taken>("Page.captureScreenshot", asked).await;
        let main = self.main();
        let view: View = main.call("view", &[]).await?;
        self.raise().await?;
        let Taken { data: mut base64 } = taken(json!({ "format": "png", "captureBeyondViewport": false })).await?;
        if view.scale != 1.0 && !self.is_hosted {
            // Chrome draws what is behind a translucent box wrong when it makes the picture smaller itself.
            base64 = match main.call("shrink", &[json!(base64)]).await {
                Ok(smaller) => smaller,
                Err(_) => taken(json!({ "format": "png", "captureBeyondViewport": false, "clip": view })).await?.data,
            };
        }
        Ok(Screenshot { mime: "image/png".into(), base64 })
    }
}
