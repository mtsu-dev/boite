//! Where a tab goes: to an address, back and forward, or to the page of a tab it takes the place of.

use crate::tab::Tab;
use anyhow::{Context, Result, bail};
use api::browser::{ColorScheme, Direction, Reply, Sizing};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

/// How long an answer takes to begin at most. A page that has not loaded by then is acted in as it is.
const LOADS_WITHIN: Duration = Duration::from_secs(20);
/// The page a link leads to has to be there by then, or the action says that it is still loading.
pub const MOVES_WITHIN: Duration = Duration::from_secs(10);
/// What Chrome says of an address that led to no page, as a file does.
const ABORTED: &str = "net::ERR_ABORTED";

/// What became of an address.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Gone {
    /// Another document comes: not for another place in the same one.
    loader_id: Option<String>,
    error_text: Option<String>,
    is_download: bool,
}

impl Tab {
    pub(crate) async fn leave_for(&self, url: &str) -> Result<Gone> {
        // Its events come once it answered: of a page that left before, nobody hears that it is there.
        if self.is_nowhere() {
            self.session.order("Page.enable", json!({})).await?;
        }
        let asked = self.session.ask("Page.navigate", json!({ "url": url }));
        // A server that says nothing for so long is waited for in the page.
        let loading = || Gone { loader_id: Some(String::new()), ..Gone::default() };
        timeout(LOADS_WITHIN, asked).await.unwrap_or_else(|_| Ok(loading()))
    }

    /// Whether the document after `before` came in time.
    async fn has_come(&self, before: u64, first: bool) -> Result<bool> {
        let there = |page: &crate::Page| page.document > before && page.ready;
        let is_there = self.until(Instant::now() + MOVES_WITHIN, there).await?;
        // So that nothing goes back to where no page was.
        if first && is_there {
            self.session.insist("Page.resetNavigationHistory", json!({})).await?;
        }
        Ok(is_there)
    }

    /// Shows an address, and returns once its document is there.
    pub async fn go(&self, url: &str) -> Result<()> {
        let (before, first) = (self.page().document, self.is_nowhere());
        let gone = self.leave_for(url).await?;
        if let Some(error) = gone.error_text.filter(|error| error != ABORTED) {
            bail!("{url} could not be opened: {error}");
        }
        if gone.loader_id.is_some() && !gone.is_download {
            self.has_come(before, first).await?;
        }
        Ok(())
    }

    /// The same for an agent, which is told what is there. A person, who opens it `by_hand`, sees it come.
    pub(crate) async fn arrive(self: &Arc<Self>, url: &str, by_hand: bool) -> Result<Reply> {
        let (before, first) = (self.page().document, self.is_nowhere());
        self.page.send_modify(|page| page.dialogs.clear());
        let Gone { loader_id, error_text, is_download } = self.leave_for(url).await?;
        if is_download {
            return Ok(Reply { value: Some(json!({ "download": true })), ..Reply::default() });
        }
        if let Some(error) = error_text {
            if !by_hand || error == ABORTED {
                bail!("{url} could not be opened: {error}");
            }
            // The address stays, for them to correct.
            self.is_at(url, "");
            let value = json!({ "ok": false, "url": url, "error": error });
            return Ok(Reply { url: Some(url.into()), title: Some(String::new()), value: Some(value), ..Reply::default() });
        }
        if by_hand {
            if first {
                self.is_at(url, "");
            }
            let value = json!({ "ok": true, "navigated": true, "loading": loader_id.is_some() });
            return Ok(self.at(value));
        }
        let mut told = json!({ "ok": true, "navigated": true });
        let is_there = loader_id.is_none() || self.has_come(before, first).await?;
        let document = self.page().document;
        if is_there && self.rest(document).await? {
            // Its title comes to the browser by another way, a moment later.
            let title: Option<String> = self.main().call("get", &[json!("title")]).await.ok();
            title.into_iter().for_each(|title| self.page.send_modify(|page| page.title = title));
            if let Some(status) = self.page().http_error {
                told["note"] = format!("the server answered {status}").into();
            }
        } else {
            told["loading"] = true.into();
            told["note"] = "the page is still loading; use snapshot to inspect its state".into();
        }
        let page = self.page();
        (told["url"], told["title"]) = (page.url.as_str().into(), page.title.as_str().into());
        if !page.dialogs.is_empty() {
            told["dialogs"] = json!(page.dialogs);
        }
        drop(page);
        Ok(self.at(told))
    }

    /// An answer that says where the page is.
    fn at(&self, value: Value) -> Reply {
        let page = self.page();
        Reply { url: Some(page.url.clone()), title: Some(page.title.clone()), value: Some(value), ..Reply::default() }
    }

    /// Takes the place of a tab of another browser: the same address, the same size and the same colors.
    pub async fn follow_on(self: &Arc<Self>, before: &Self) -> Result<()> {
        self.wake().await?;
        *self.fitted.lock() = *before.fitted.lock();
        let (url, title, sizing, size, colors) = {
            let page = before.page();
            (page.url.clone(), page.title.clone(), page.sizing, page.size, page.colors)
        };
        if size.is_some() || sizing != Sizing::Free {
            let fitted = *self.fitted.lock();
            self.resize(size, sizing).await?;
            *self.fitted.lock() = fitted;
        }
        if colors != ColorScheme::System {
            self.color(colors).await?;
        }
        if !before.is_nowhere() {
            self.leave_for(&url).await?;
            self.is_at(&url, &title);
        }
        Ok(())
    }

    /// Has the page think that the person likes light or dark.
    pub(crate) async fn color(&self, colors: ColorScheme) -> Result<()> {
        let value = match colors {
            ColorScheme::Light => "light",
            ColorScheme::Dark => "dark",
            ColorScheme::System => "",
        };
        self.page.send_modify(|page| page.colors = colors);
        let media = json!({ "features": [{ "name": "prefers-color-scheme", "value": value }] });
        self.session.order("Emulation.setEmulatedMedia", media).await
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
}
