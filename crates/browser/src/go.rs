//! Where a tab goes: to an address, back and forward, or to the page of a tab it takes the place of.

use crate::{console::is_near, kit::IDLES_WITHIN, tab::Tab};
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
        self.lets_go().await;
        // Its events come once it answered: of a page that left before, nobody hears that it is there.
        if self.is_nowhere() {
            self.session.order("Page.enable", json!({})).await?;
        }
        // A view of the app asks for a page before anybody hears of it.
        if self.is_hosted && !is_near(url) {
            drop(self.session.send("Runtime.disable", json!({})));
            self.turns_to(url.into(), None);
        }
        let asked = self.session.ask("Page.navigate", json!({ "url": url }));
        // A server that says nothing for so long is waited for in the page.
        let loading = || Gone { loader_id: Some(String::new()), ..Gone::default() };
        let gone: Result<Gone> = timeout(LOADS_WITHIN, asked).await.unwrap_or_else(|_| Ok(loading()));
        // The page stays, and so does whoever listens to it.
        if gone.as_ref().is_ok_and(|gone| gone.is_download || gone.error_text.is_some()) {
            let stays = self.page().url.clone();
            self.turns_to(stays, None);
        }
        gone
    }

    /// Stops a script that holds the page: nobody leaves such a page, and what it does counts no more.
    /// Before the order to leave: once the server answered, Chrome keeps every other one until the page is gone.
    pub async fn lets_go(&self) {
        self.main().frees(IDLES_WITHIN).await;
    }

    /// Stays where it is: while an address is waited for, the page before it does nothing that it is asked.
    fn give_up(&self) {
        drop(self.session.send("Page.stopLoading", json!({})));
        let stays = self.page().url.clone();
        self.turns_to(stays, None);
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
        let (before, first) = self.stands();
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
        let (before, first) = self.stands();
        let raised = self.page().dialogs_raised;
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
            return Ok(Reply {
                url: Some(url.into()),
                title: Some(String::new()),
                value: Some(value),
                ..Reply::default()
            });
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
        if !is_there && document == before {
            self.give_up();
            let within = (LOADS_WITHIN + MOVES_WITHIN).as_secs();
            bail!("{url} did not answer within {within} s; open it again once its server does");
        }
        if is_there && self.rest(document).await? {
            // Its title comes to the browser by another way, a moment later.
            let title: Option<String> = self.main().call("get", &[json!("title")]).await.ok();
            title.into_iter().for_each(|title| self.page.send_modify(|page| page.title = title));
            let refused = self.page().http_error.map(|status| format!("the server answered {status}"));
            told["note"] = json!(self.checked().await.or(refused));
        } else {
            told["loading"] = true.into();
            told["note"] = "the page is still loading; use snapshot to inspect its state".into();
        }
        if told["note"].is_null() {
            told.as_object_mut().map(|told| told.remove("note"));
        }
        let page = self.page();
        (told["url"], told["title"]) = (page.url.as_str().into(), page.title.as_str().into());
        let dialogs = page.dialogs_since(raised);
        if !dialogs.is_empty() {
            told["dialogs"] = json!(dialogs);
        }
        drop(page);
        Ok(self.at(told))
    }

    /// Passes the check that a site puts before its page, and waits for what comes after it.
    pub(crate) async fn checked(&self) -> Option<String> {
        let note = self.pass_check().await?;
        let document = self.page().document;
        let _ = self.rest(document).await;
        Some(note)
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
            // A picture of the tab before is none of this one.
            self.page.send_modify(|now| now.shown = page.shown + 1);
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
        let before = {
            let page = self.page();
            (page.document, page.moves)
        };
        self.lets_go().await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use std::iter::from_fn;
    use tokio::sync::mpsc::unbounded_channel;

    #[tokio::test(start_paused = true)]
    async fn a_server_that_says_nothing_is_named_and_waited_for_no_more() {
        let (orders, mut ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "tab", None, None, unbounded_channel().0);
        tab.is_at("https://before.example/", "Before");
        let refused = tab.arrive("https://silent.example/", false).await.unwrap_err().to_string();
        assert!(refused.starts_with("https://silent.example/ did not answer within 30 s"), "{refused}");
        assert!(from_fn(|| ordered.try_recv().ok()).any(|order| order.contains("Page.stopLoading")));
    }
}
