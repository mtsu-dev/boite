//! What is done in a tab. An action is data, one function runs it, and it returns once the page has taken it: when it
//! no longer changes, or when the page it leads to is there.

use crate::{
    input::bits,
    kit::{Frame, moved},
    net,
    tab::Tab,
};
use anyhow::{Context, Result, anyhow, bail};
use api::browser::{Acted, Action, Click, ColorScheme, Direction, Reply, Screenshot, Sizing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

/// The page a link leads to has to be there by then, or the action says that it is still loading.
const MOVES_WITHIN: Duration = Duration::from_secs(10);
/// A page is at rest when it has not changed for as long as this.
const QUIET: Duration = Duration::from_millis(100);
/// How long a page that never rests is waited for.
const RESTS_WITHIN: Duration = Duration::from_secs(1);
/// A request that is older is not the answer to what was just done.
const YOUNG: Duration = Duration::from_millis(1500);

/// Runs one action in a tab. Those that are not of one page, such as opening a tab, are for whoever holds the browser.
pub async fn act(tab: &Arc<Tab>, action: &Action) -> Result<Reply> {
    tab.wake().await?;
    let read = |value: Value| Ok(Reply { value: Some(value), ..Reply::default() });
    match action {
        Action::Snapshot(look) => read(tab.snapshot(look).await?),
        Action::Get { what, selector, name } => {
            let frame = tab.frame_of(selector.as_deref().unwrap_or_default())?;
            read(frame.call("get", &[json!(what), json!(selector), json!(name)]).await?)
        }
        Action::Evaluate { expression } => {
            let value = tab.evaluate(expression).await;
            read(value.map_err(|error| {
                if moved(&error) { anyhow!("the page moved before the script ended") } else { error }
            })?)
        }
        Action::Screenshot => Ok(Reply { screenshot: Some(tab.picture().await?), ..Reply::default() }),
        Action::Diagnostics { clear } => {
            let told = json!({ "health": tab.page().health(), "diagnostics": tab.page().complaints });
            if *clear {
                tab.page.send_modify(|page| page.complaints.clear());
            }
            read(told)
        }
        Action::Network { filter } => {
            read(json!({ "started": false, "calls": tab.page().calls.told(filter.as_deref()) }))
        }
        Action::NetworkDetail { call_id } => read(json!(net::detail(tab, call_id).await?)),
        Action::NetworkStop => {
            tab.page.send_modify(|page| page.calls.forget());
            Ok(Reply::default())
        }
        Action::Dialog { decision, text } => {
            let mut answers = tab.answers.lock();
            if *decision != api::browser::Decision::Status {
                *answers = (*decision, text.clone());
            }
            read(json!({ "ok": true, "decision": answers.0, "text": answers.1 }))
        }
        _ => {
            let before = {
                let page = tab.page();
                (page.document, page.url.clone())
            };
            tab.page.send_modify(|page| page.dialogs.clear());
            let done = perform(tab, action).await?;
            let loading = !tab.rest(before.0).await?;
            read(json!(tab.after(before, done, loading).await))
        }
    }
}

/// What an action has to say beside where the page is now.
#[derive(Default)]
struct Done {
    value: Option<Value>,
    note: Option<String>,
}

async fn perform(tab: &Arc<Tab>, action: &Action) -> Result<Done> {
    let mut done = Done::default();
    match action {
        Action::Navigate { url } | Action::Open { url, .. } => tab.go(url).await?,
        Action::History { direction } => tab.travel(*direction).await?,
        Action::Click(click) => done.note = tab.click_on(click, "clicked").await?,
        Action::Hover { selector } => {
            let (at, note) = tab.aim(selector, "hovered", false).await?;
            tab.mouse("mouseMoved", at.x, at.y, json!({})).await?;
            done.note = note;
        }
        Action::Check { selector, force } => done.note = tab.tick(selector, *force, true).await?,
        Action::Uncheck { selector, force } => done.note = tab.tick(selector, *force, false).await?,
        Action::Focus { selector } => tab.frame_of(selector)?.call("focus", &[json!(selector)]).await?,
        Action::Scrollintoview { selector } => tab.frame_of(selector)?.call("reveal", &[json!(selector)]).await?,
        Action::Fill { selector, text } => done.note = tab.write(selector, text, true).await?,
        Action::Type { selector, text } => done.note = tab.write(selector, text, false).await?,
        Action::Select { selector, values } => done.value = Some(json!(tab.select(selector, values).await?)),
        Action::Press { key } => tab.press(key).await?,
        Action::Scroll { x, y, selector } => {
            let frame = tab.frame_of(selector.as_deref().unwrap_or_default())?;
            done.value = Some(frame.call("scroll", &[json!(x), json!(y), json!(selector)]).await?);
        }
        Action::Wait(wait) => tab.wait(wait).await?,
        Action::Resize { width, height } => tab.resize(Some((*width, *height)), Sizing::Pinned).await?,
        Action::Preset { preset, orientation } => tab.resize(Some(preset.size(*orientation)), Sizing::Pinned).await?,
        Action::ResetViewport => tab.give_back().await?,
        Action::Appearance { color_scheme } => {
            let value = match color_scheme {
                ColorScheme::Light => "light",
                ColorScheme::Dark => "dark",
                ColorScheme::System => "",
            };
            let media = json!({ "features": [{ "name": "prefers-color-scheme", "value": value }] });
            tab.session.order("Emulation.setEmulatedMedia", media).await?;
        }
        Action::Status
        | Action::Profiles
        | Action::ProfileAdd { .. }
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
        | Action::Script(_)
        | Action::Unknown => bail!("this is not done in a page"),
    }
    Ok(done)
}

/// A place in the page, and what is drawn over the element there.
#[derive(Deserialize)]
pub(crate) struct Place {
    pub x: f64,
    pub y: f64,
    over: Option<String>,
}

/// An option of a list that a page builds itself.
#[derive(Deserialize)]
struct Pick {
    r#ref: String,
    name: String,
    chosen: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Choices {
    native: bool,
    names: Vec<String>,
    picks: Vec<Option<Pick>>,
}

impl Tab {
    pub(crate) fn main(&self) -> Frame {
        self.frames.lock()[0].clone()
    }

    /// The document that has a target: the page, or the frame that the ref names.
    pub(crate) fn frame_of(&self, target: &str) -> Result<Frame> {
        let named = target.trim_start_matches('@');
        let prefix = named.rfind('e').map_or("", |at| &named[..at]);
        let frames = self.frames.lock();
        let is_ref = prefix.strip_prefix('f').is_some_and(|number| number.parse::<u32>().is_ok());
        let found = frames.iter().find(|frame| !is_ref || frame.prefix == prefix);
        found.cloned().with_context(|| format!("ref {target} is of a frame that left the page; take a new snapshot"))
    }

    /// Where the pointer goes for a target, in the page. Something drawn over it there refuses it, unless `force`.
    async fn aim(&self, target: &str, doing: &str, force: bool) -> Result<(Place, Option<String>)> {
        let mut frame = self.frame_of(target)?;
        let note = frame.call("check", &[target.into()]).await?;
        let mut place: Place = frame.call("point", &[target.into(), json!({ "doing": doing, "force": force })]).await?;
        while let Some((prefix, shown)) = frame.shown_in {
            frame = self
                .frames
                .lock()
                .iter()
                .find(|frame| frame.prefix == prefix)
                .cloned()
                .context("the frame left the page")?;
            let out: Place = frame.call("through", &[shown.into(), place.x.into(), place.y.into()]).await?;
            place = Place { over: place.over.or(out.over), ..out };
        }
        match &place.over {
            Some(over) if !force => {
                bail!("{over} is drawn over it, so nothing was {doing}: deal with that first, or use --force")
            }
            _ => Ok((place, note)),
        }
    }

    async fn click_on(&self, click: &Click, doing: &str) -> Result<Option<String>> {
        let (at, note) = self.aim(&click.selector, doing, click.force).await?;
        let count = click.count.unwrap_or(1);
        if at.over.is_some() {
            let press = [json!(click.selector), count.into()];
            self.frame_of(&click.selector)?.call::<()>("press", &press).await?;
            return Ok(Some("something is drawn over it, so the page was told of a click that no pointer made".into()));
        }
        self.click(at.x, at.y, click.button.unwrap_or_default(), 1..=count, bits(&click.modifiers)).await?;
        Ok(note)
    }

    async fn tick(&self, target: &str, force: bool, wanted: bool) -> Result<Option<String>> {
        let frame = self.frame_of(target)?;
        if frame.call::<bool>("ticked", &[target.into()]).await? == wanted {
            return Ok(None);
        }
        let click = Click { selector: target.into(), force, ..Click::default() };
        let note = self.click_on(&click, if wanted { "checked" } else { "unchecked" }).await?;
        if frame.call::<bool>("ticked", &[target.into()]).await.is_ok_and(|ticked| ticked != wanted) {
            bail!("the page took the click and left it {}", if wanted { "unchecked" } else { "checked" });
        }
        Ok(note)
    }

    async fn write(&self, target: &str, text: &str, all: bool) -> Result<Option<String>> {
        let frame = self.frame_of(target)?;
        let note = frame.call("check", &[target.into()]).await?;
        let holds: String = frame.call("enter", &[target.into(), all.into()]).await?;
        match (holds.as_str(), text) {
            ("set", _) => frame.call::<()>("set", &[target.into(), text.into()]).await?,
            ("text", "") if all => self.press("Delete").await?,
            (_, "") => {}
            _ if all => self.session.order("Input.insertText", json!({ "text": text })).await?,
            _ => self.type_text(text).await?,
        }
        Ok(note)
    }

    async fn select(&self, target: &str, values: &[String]) -> Result<Vec<String>> {
        let frame = self.frame_of(target)?;
        let mut choices: Choices = frame.call("choices", &[target.into(), json!(values)]).await?;
        if choices.native {
            return frame.call("select", &[target.into(), json!(values)]).await;
        }
        let click = |target: &str| Click { selector: target.into(), ..Click::default() };
        // Closed, or its options come with what is typed or loaded.
        if choices.picks.iter().any(Option::is_none) {
            self.click_on(&click(target), "selected").await?;
            let document = self.page().document;
            self.rest(document).await?;
            choices = frame.call("choices", &[target.into(), json!(values)]).await?;
        }
        let missing = choices.picks.iter().zip(values).find(|(pick, _)| pick.is_none());
        if let Some((_, value)) = missing {
            bail!("no option {value:?}; options are {}", json!(choices.names));
        }
        let picks: Vec<_> = choices.picks.into_iter().flatten().collect();
        for pick in picks.iter().filter(|pick| !pick.chosen) {
            self.click_on(&click(&pick.r#ref), "selected").await?;
        }
        Ok(picks.into_iter().map(|pick| pick.name).collect())
    }

    /// Back, forward or again.
    pub(crate) async fn travel(&self, direction: Direction) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct History {
            current_index: usize,
            entries: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            id: i64,
        }
        let before = (self.page().document, self.page().moves);
        if direction == Direction::Reload {
            self.session.order("Page.reload", json!({})).await?;
        } else {
            let history: History = self.session.ask("Page.getNavigationHistory", json!({})).await?;
            let back = direction == Direction::Back;
            let to = if back { history.current_index.checked_sub(1) } else { Some(history.current_index + 1) };
            let entry = to.and_then(|to| history.entries.get(to));
            let entry = entry
                .with_context(|| format!("there is no page to go {} to", if back { "back" } else { "forward" }))?;
            self.session.order("Page.navigateToHistoryEntry", json!({ "entryId": entry.id })).await?;
        }
        let there = |page: &crate::Page| page.moves > before.1 || (page.document > before.0 && page.ready);
        self.until(Instant::now() + MOVES_WITHIN, there).await.map(drop)
    }

    /// Returns when the page is at rest. `false` says that it is still on its way to another, after `document`.
    pub(crate) async fn rest(&self, document: u64) -> Result<bool> {
        self.settle().await;
        let moves = self.page().starting || self.page().document != document;
        if moves {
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

    async fn after(&self, before: (u64, String), done: Done, loading: bool) -> Acted {
        // Its title comes to the browser by another way, a moment later.
        let title: Option<String> = self.main().call("get", &[json!("title")]).await.ok();
        let page = self.page();
        let navigated = page.document != before.0;
        let is_elsewhere = navigated || page.url != before.1;
        let refused = page.http_error.filter(|_| navigated).map(|status| format!("the server answered {status}"));
        Acted {
            ok: true,
            url: is_elsewhere.then(|| page.url.clone()),
            title: title.filter(|_| is_elsewhere),
            navigated,
            loading,
            note: done.note.or(refused),
            dialogs: page.dialogs.clone(),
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
        let view: View = self.main().call("view", &[]).await?;
        let mut asked = json!({ "format": "png" });
        if view.scale != 1.0 {
            asked["clip"] = json!(view);
        }
        let Taken { data } = self.session.ask("Page.captureScreenshot", asked).await?;
        Ok(Screenshot { mime: "image/png".into(), base64: data })
    }
}
