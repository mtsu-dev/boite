//! Waiting for what an agent names: a state of the page, an address, something shown in it.

use crate::{Page, kit::moved, tab::Tab};
use anyhow::{Result, bail};
use api::browser::{Load, Wait};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

const NETWORK_QUIET: Duration = Duration::from_millis(500);
const WAITS: Duration = Duration::from_secs(10);

impl Tab {
    pub(crate) async fn wait(&self, wait: &Wait) -> Result<()> {
        let most = wait.timeout_ms.map_or(WAITS, Duration::from_millis);
        let end = Instant::now() + most;
        let met = if let Some(load) = wait.load {
            self.wait_load(load, end).await?
        } else if let Some(url) = &wait.url {
            self.until(end, |page| is_like(url, &page.url)).await?
        } else if wait.r#fn.is_some() || wait.selector.is_some() || wait.text.is_some() {
            self.wait_in_page(wait, end).await?
        } else {
            sleep(Duration::from_millis(wait.ms.unwrap_or_default())).await;
            true
        };
        if !met {
            bail!("it did not come within {} ms; the page is {}", most.as_millis(), self.page().url);
        }
        Ok(())
    }

    async fn wait_load(&self, load: Load, end: Instant) -> Result<bool> {
        match load {
            Load::Domcontentloaded => self.until(end, |page| page.ready && !page.starting).await,
            Load::Load => self.until(end, |page| page.loaded && !page.starting).await,
            Load::Networkidle => loop {
                let still = |page: &Page| !page.starting && !page.calls.busy(Duration::MAX);
                if !self.until(end, still).await? {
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
            let frame = self.frame_of(wait.selector.as_deref().unwrap_or_default())?;
            return frame.call("until", &[asked, json!(left.as_millis())]).await;
        };
        let script = format!(
            "(async () => {{ const end = performance.now() + {}; while (performance.now() < end) {{ \
             const met = await ({condition}); if (typeof met === 'function' ? await met() : met) return true; \
             await new Promise(requestAnimationFrame) }} return false }})()",
            left.as_millis()
        );
        self.evaluate(&script).await
    }
}

/// Whether an address is one that `wanted` allows: `**` is any part of it, `*` any part between two slashes. One with
/// neither is looked for anywhere in it.
fn is_like(wanted: &str, url: &str) -> bool {
    fn fits(wanted: &[u8], url: &[u8]) -> bool {
        match wanted {
            [] => url.is_empty(),
            [b'*', b'*', rest @ ..] => (0..=url.len()).any(|at| fits(rest, &url[at..])),
            [b'*', rest @ ..] => {
                let most = url.iter().position(|byte| *byte == b'/').unwrap_or(url.len());
                (0..=most).any(|at| fits(rest, &url[at..]))
            }
            [first, rest @ ..] => url.first() == Some(first) && fits(rest, &url[1..]),
        }
    }
    if wanted.contains('*') { fits(wanted.as_bytes(), url.as_bytes()) } else { url.contains(wanted) }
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
            ("/inbox", "https://a.b/inbox?x", true),
        ] {
            assert_eq!(is_like(wanted, url), like, "{wanted} {url}");
        }
    }
}
