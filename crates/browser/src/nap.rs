//! A tab that nobody uses sleeps: its timers and what it draws stop, and it takes no processor. It wakes for whoever
//! needs it.

use crate::tab::Tab;
use anyhow::Result;
use serde_json::json;
use std::time::Duration;
use tokio::time::{Instant, sleep_until};

impl Tab {
    /// Has the page think it is in sight and has the keyboard. This ends before the tab goes anywhere: Chrome 157 loses
    /// a page that leaves in the middle of it.
    pub async fn wake(&self) -> Result<()> {
        self.uses.send_replace(Instant::now());
        let mut asleep = self.asleep.lock().await;
        if self.page().crashed {
            self.session.order("Page.reload", json!({})).await?;
            self.page.send_modify(|page| page.crashed = false);
        }
        if *asleep {
            self.session.order("Page.setWebLifecycleState", json!({ "state": "active" })).await?;
            self.session.order("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
            *asleep = false;
        }
        Ok(())
    }

    /// Lets the page sleep each time nobody used it for as long as `patience`, until it is gone.
    pub async fn doze(&self, patience: impl Fn() -> Duration) {
        let (mut uses, mut page) = (self.uses.subscribe(), self.page.subscribe());
        loop {
            let until = *uses.borrow_and_update() + patience();
            tokio::select! {
                _ = uses.changed() => continue,
                _ = page.wait_for(|page| page.lost.is_some()) => return,
                () = sleep_until(until) => {}
            }
            {
                let mut asleep = self.asleep.lock().await;
                // One that is used meanwhile says so first, and then waits for this.
                if !self.is_watched() && !uses.has_changed().unwrap_or(true) {
                    // Only a page that thinks it is out of sight can sleep.
                    drop(self.session.send("Emulation.setFocusEmulationEnabled", json!({ "enabled": false })));
                    let frozen = json!({ "state": "frozen" });
                    *asleep = self.session.order("Page.setWebLifecycleState", frozen).await.is_ok();
                }
            }
            tokio::select! {
                _ = uses.changed() => {}
                _ = page.wait_for(|page| page.lost.is_some()) => return,
            }
        }
    }
}
