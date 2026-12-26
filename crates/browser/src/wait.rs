//! Waiting for what an agent names: a state of the page, an address, something shown in it.

use crate::{
    Page,
    act::YOUNG,
    hand::{FRAME_ANSWERS, is_ref},
    kit::moved,
    tab::Tab,
};
use anyhow::{Result, bail};
use api::browser::{Load, Wait};
use futures_util::{
    future::ready,
    stream::{FuturesUnordered, StreamExt},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

const NETWORK_QUIET: Duration = Duration::from_millis(500);
const WAITS: Duration = Duration::from_secs(10);
/// How often the frames of other sites are looked at.
const LOOKS_AGAIN: Duration = Duration::from_millis(250);

impl Tab {
    pub(crate) async fn wait(&self, wait: &Wait) -> Result<()> {
        let most = wait.timeout_ms.map_or(WAITS, Duration::from_millis);
        let end = Instant::now() + most;
        let asked = self.page().asks.as_ref().map(|asks| asks.request.id.clone());
        let met = async {
            if let Some(ms) = wait.ms {
                sleep(Duration::from_millis(ms)).await;
                Ok(true)
            } else if let Some(load) = wait.load {
                self.wait_load(load, end).await
            } else if let Some(url) = &wait.url {
                self.until(end, |page| is_like(url, &page.url)).await
            } else {
                self.wait_in_page(wait, end).await
            }
        };
        let met = tokio::select! {
            met = met => met?,
            id = self.asks_after(asked), if wait.ms.is_none() => bail!(
                "stopped waiting: passkey request {id} of the page waits for an answer; browser passkey status shows it"
            ),
        };
        if !met {
            bail!("wait timed out after {} ms", most.as_millis());
        }
        Ok(())
    }

    /// Gives the passkey that the page asks for after the one it `asked` for: what else it was to do comes after that.
    pub(crate) async fn asks_after(&self, asked: Option<String>) -> String {
        let mut page = self.changes();
        let other = |page: &Page| {
            page.asks.as_ref().map(|asks| asks.request.id.clone()).filter(|id| Some(id) != asked.as_ref())
        };
        let found = page.wait_for(|page| other(page).is_some()).await.ok().and_then(|page| other(&page));
        match found {
            Some(id) => id,
            None => std::future::pending().await,
        }
    }

    async fn wait_load(&self, load: Load, end: Instant) -> Result<bool> {
        match load {
            Load::Domcontentloaded => self.until(end, |page| page.ready && !page.starting).await,
            Load::Load => self.until(end, |page| page.loaded && !page.starting).await,
            Load::Networkidle => loop {
                // A call that takes long is a page that listens. Nothing says when one has come to that.
                let still = |page: &Page| page.loaded && !page.starting && !page.calls.busy(YOUNG);
                if !self.until(end.min(Instant::now() + YOUNG), still).await? {
                    if Instant::now() < end {
                        continue;
                    }
                    return Ok(false);
                }
                let since = self.page().calls.quiet_since().unwrap_or_else(Instant::now).elapsed();
                let Some(left) = NETWORK_QUIET.checked_sub(since) else { return Ok(true) };
                if !self.until(Instant::now() + left, |page| !still(page)).await? {
                    return Ok(true);
                }
            },
        }
    }

    /// Asks each document the page becomes until one of them shows it.
    async fn wait_in_page(&self, wait: &Wait, end: Instant) -> Result<bool> {
        loop {
            let document = self.page().document;
            let left = end.saturating_duration_since(Instant::now());
            match timeout(left, self.shows(wait, left)).await {
                Err(_) => return Ok(false),
                Ok(Err(error)) if moved(&error) => {
                    if !self.until(end, |page| page.document > document && page.ready).await? {
                        return Ok(false);
                    }
                }
                Ok(met) => return met,
            }
        }
    }

    async fn shows(&self, wait: &Wait, left: Duration) -> Result<bool> {
        let Some(condition) = &wait.r#fn else {
            let asked = json!({ "selector": wait.selector, "text": wait.text });
            let target = wait.selector.as_deref().unwrap_or_default();
            if is_ref(target) {
                let frame = self.frame_of(target).await?;
                return frame.once("until", &[asked, json!(left.as_millis())]).await;
            }
            let (page, for_long) = (self.main(), [asked.clone(), json!(left.as_millis())]);
            return tokio::select! {
                shows = page.once("until", &for_long) => shows,
                () = self.shows_in_a_frame(&asked) => Ok(true),
            };
        };
        let script = format!(
            "(async () => {{ const end = performance.now() + {}; while (performance.now() < end) {{ \
             try {{ const met = await ({condition}); if (typeof met === 'function' ? await met() : met) return true }} catch {{}} \
             await new Promise(requestAnimationFrame) }} return false }})()",
            left.as_millis()
        );
        self.evaluate(&script).await
    }

    /// Returns once a frame of another site shows it. Each is asked again and again: it cannot wait by itself, as one
    /// that is out of sight draws nothing.
    async fn shows_in_a_frame(&self, asked: &Value) {
        let now = [asked.clone(), json!(-1)];
        loop {
            sleep(LOOKS_AGAIN).await;
            let others = self.others().await;
            // All at the same time, and the first that shows it will do: the ones that hang keep nobody waiting.
            let shows = others.iter().map(|frame| timeout(FRAME_ANSWERS, frame.call::<bool>("until", &now)));
            let shows = shows.collect::<FuturesUnordered<_>>();
            if shows.any(|shows| ready(matches!(shows, Ok(Ok(true))))).await {
                return;
            }
        }
    }
}

/// Whether an address is one that `wanted` allows: `**` is any part of it, `*` any part between two slashes. One with
/// neither is looked for anywhere in it.
fn is_like(wanted: &str, url: &str) -> bool {
    if !wanted.contains('*') {
        return url.contains(wanted);
    }
    let (mut wanted, url) = (wanted.as_bytes(), url.as_bytes());
    // The places of the address that the pattern can have come to. To follow each of them in turn would take twice the
    // time with each star.
    let mut places = vec![false; url.len() + 1];
    places[0] = true;
    while let [first, rest @ ..] = wanted {
        wanted = rest;
        if *first == b'*' {
            let crosses = rest.first() == Some(&b'*');
            if crosses {
                wanted = &rest[1..];
            }
            for (at, byte) in url.iter().enumerate() {
                places[at + 1] |= places[at] && (crosses || *byte != b'/');
            }
        } else {
            for (at, byte) in url.iter().enumerate().rev() {
                places[at + 1] = places[at] && byte == first;
            }
            places[0] = false;
        }
    }
    places[url.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_like_a_pattern() {
        for (wanted, url, like) in [
            ("**/inbox", "https://a.b/c/inbox", true),
            ("**/inbox", "https://a.b/inbox?x", false),
            ("https://a.b/*", "https://a.b/c", true),
            ("https://a.b/*", "https://a.b/c/d", false),
            ("https://a.b/*/d", "https://a.b/c/d", true),
            ("https://a.b/***", "https://a.b/c/d", true),
            ("*", "", true),
            ("/inbox", "https://a.b/inbox?x", true),
        ] {
            assert_eq!(is_like(wanted, url), like, "{wanted} {url}");
        }
    }

    #[test]
    fn a_pattern_of_many_stars_takes_no_longer() {
        let (wanted, url) = ("**/".repeat(40) + "inbox", "https://a.b/".to_string() + &"c/".repeat(100));
        assert!(!is_like(&wanted, &url));
        assert!(is_like(&wanted, &(url + "inbox")));
    }
}
