//! A tab that nobody uses sleeps: its timers and what it draws stop, and it takes no processor. It wakes for whoever
//! needs it.

use crate::{go::MOVES_WITHIN, tab::Tab};
use anyhow::Result;
use serde_json::json;
use std::time::Duration;
use tokio::time::{Instant, sleep_until, timeout};

const ENDS_WITHIN: Duration = Duration::from_secs(5);

impl Tab {
    /// Has the page think it is in sight and has the keyboard. This ends before the tab goes anywhere: Chrome 157 loses
    /// a page that leaves in the middle of it.
    pub async fn wake(&self) -> Result<()> {
        self.uses.send_replace(Instant::now());
        let mut asleep = self.asleep.lock().await;
        let (crashed, document) = {
            let page = self.page();
            (page.crashed, page.document)
        };
        if crashed {
            self.session.order("Page.reload", json!({})).await?;
            // Until the page has its new process, nobody answers what is asked of it.
            self.until(Instant::now().into_std() + MOVES_WITHIN, |page| page.document > document).await?;
        } else if *asleep {
            self.session.order("Page.setWebLifecycleState", json!({ "state": "active" })).await?;
        }
        if crashed || *asleep {
            self.session.order("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
            *asleep = false;
            self.page.send_modify(|page| page.crashed = false);
        }
        Ok(())
    }

    /// Has the wait for its sleep begin again, as whoever worked with it stopped now.
    pub fn is_left(&self) {
        if self.asleep.try_lock().is_ok_and(|asleep| !*asleep) {
            self.uses.send_replace(Instant::now());
        }
    }

    /// Puts it in front of the others: Chrome can take 30 s for the picture of a tab behind another one, awake or not.
    /// Which one the desktop app shows is a person's choice.
    pub(crate) async fn raise(&self) -> Result<()> {
        if self.is_hosted { Ok(()) } else { self.session.order("Page.bringToFront", json!({})).await }
    }

    /// When somebody last needed the page, if it sleeps now and holds memory.
    pub fn sleeps_since(&self) -> Option<Instant> {
        let asleep = self.asleep.try_lock().is_ok_and(|asleep| *asleep);
        (asleep && !self.is_hosted && !self.is_watched() && !self.page().crashed).then(|| *self.uses.borrow())
    }

    /// Ends the process of a page that sleeps, and with it that of the windows it shares it with. Each loads again once
    /// somebody needs it, still signed in.
    pub async fn unload(&self) {
        let asleep = self.asleep.lock().await;
        if !*asleep || self.is_watched() {
            return;
        }
        // A page that sleeps would hold its end back. `Page.crash` writes a report, as if it had failed.
        let ends = async {
            self.session.order("Page.setWebLifecycleState", json!({ "state": "active" })).await?;
            self.session.order("Page.navigate", json!({ "url": "chrome://kill" })).await?;
            // The answer comes before the end. A page that loads again in between ends with its process.
            drop(self.page.subscribe().wait_for(|page| page.crashed || page.lost.is_some()).await);
            anyhow::Ok(())
        };
        let _ = timeout(ENDS_WITHIN, ends).await;
        self.page.send_modify(|page| page.crashed = true);
    }

    /// Lets the page sleep each time nobody used it for as long as `patience`, until it is gone.
    pub async fn doze(&self, patience: impl Fn() -> Duration) {
        let (mut uses, mut page) = (self.uses.subscribe(), self.page.subscribe());
        // When it could not sleep last.
        let mut stayed = None;
        loop {
            let until = stayed.max(Some(*uses.borrow_and_update())).unwrap_or_else(Instant::now) + patience();
            tokio::select! {
                _ = uses.changed() => continue,
                _ = page.wait_for(|page| page.lost.is_some()) => return,
                () = sleep_until(until) => {}
            }
            {
                let mut asleep = self.asleep.lock().await;
                // One that is used meanwhile says so first, and then waits for this.
                let is_needed = self.is_watched() || self.is_acted_on() || self.page().crashed;
                if !is_needed && !uses.has_changed().unwrap_or(true) {
                    // Only a page that thinks it is out of sight can sleep.
                    drop(self.session.send("Emulation.setFocusEmulationEnabled", json!({ "enabled": false })));
                    let frozen = json!({ "state": "frozen" });
                    *asleep = self.session.order("Page.setWebLifecycleState", frozen).await.is_ok();
                    if !*asleep {
                        // One that passes from one process to another cannot, for a moment.
                        drop(self.session.send("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })));
                        stayed = Some(Instant::now());
                        continue;
                    }
                }
            }
            tokio::select! {
                _ = uses.changed() => {}
                _ = page.wait_for(|page| page.lost.is_some()) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use serde_json::Value;
    use std::sync::Arc;
    use tokio::sync::mpsc::unbounded_channel;

    #[tokio::test]
    async fn a_page_that_cannot_sleep_stays_as_it_was_and_tries_again() {
        let (orders, mut ordered) = unbounded_channel();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "tab", Some("frame".into()), None, unbounded_channel().0);
        while ordered.try_recv().is_ok() {}
        let dozing: Arc<Tab> = tab.clone();
        let dozes = host::task::spawn(async move { dozing.doze(|| Duration::from_millis(1)).await });
        let mut next = async || -> Value {
            let order = timeout(ENDS_WITHIN, ordered.recv()).await.expect("it tries").unwrap();
            serde_json::from_str(&order).unwrap()
        };
        for sleeps in [false, true] {
            assert_eq!(next().await["params"]["enabled"], false);
            let order = next().await;
            assert_eq!(order["params"]["state"], "frozen");
            let mut answer = json!({ "id": order["id"], "sessionId": "view" });
            match sleeps {
                true => answer["result"] = json!({}),
                false => answer["error"] = json!({ "code": -32000, "message": "Not attached to an active page" }),
            }
            root.hear(&answer.to_string());
            if !sleeps {
                assert_eq!(next().await["params"]["enabled"], true, "it is in sight again");
            }
        }
        dozes.abort();
    }
}
