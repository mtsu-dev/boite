//! What is done with a message for a conversation that its provider forgot: it goes, or behind a summary, or stays.

use super::{App, Order, Shown};
use crate::{
    composer::cold::{Cold, Said, Wish, forgotten},
    kept,
    store::News,
};
use api::{
    ThreadId, Time, capabilities,
    threads::{Compact, CompactParams, ThreadParams},
};
use egui::Context;

impl App {
    pub(super) fn cold(&mut self, ctx: &Context, wish: Wish) -> Option<()> {
        match wish {
            Wish::Weigh(cold) => {
                let thread_id = cold.thread;
                self.composer.cold = Some(*cold);
                self.link.try_ask::<capabilities::Get>(ThreadParams { thread_id }, move |answer| {
                    News::Cold(thread_id, Said::Can(answer.is_ok_and(|can| can.compaction.available)))
                });
            }
            Wish::Compact { always } => {
                self.decided(always, kept::Cold::Compact);
                let cold = self.composer.cold.as_mut()?;
                (cold.asks, cold.compacts) = (false, true);
                let thread_id = cold.thread;
                let params = CompactParams { thread_id, expected_selection_version: None };
                self.link.try_ask::<Compact>(params, move |answer| {
                    News::Cold(thread_id, Said::Behind(answer.map(|turn| turn.id).map_err(|problem| problem.message)))
                });
            }
            Wish::Send { always } => {
                self.decided(always, kept::Cold::Send);
                let Cold { thread, goes, .. } = self.composer.cold.take()?;
                let shown = Shown::Thread(thread);
                let prompt = self.composer.drafts.of(shown).leave();
                self.obey(ctx, Order::Send(shown, prompt.into(), false))?;
                if goes {
                    self.go_on(shown);
                }
            }
            Wish::Leave => self.composer.cold = None,
        }
        Some(())
    }

    fn decided(&mut self, always: bool, on: kept::Cold) {
        if always {
            self.sidebar.kept.cold = on;
        }
    }

    pub(super) fn weighed(&mut self, ctx: &Context, thread: ThreadId, said: Said) -> Option<()> {
        let behind = &mut self.composer.behind;
        let left = behind.iter().position(|cold| cold.thread == thread).filter(|_| matches!(said, Said::Behind(_)));
        let cold = match left {
            Some(left) => behind.swap_remove(left),
            // The one of another conversation still waits for its own answer.
            None => self.composer.cold.take_if(|cold| cold.thread == thread)?,
        };
        let here = self.shown == Shown::Thread(thread);
        let written = self.composer.drafts.of(Shown::Thread(thread));
        // With other words in the box, or elsewhere before they chose, the person thinks again.
        if !cold.holds(written) || !here && !cold.compacts {
            return None;
        }
        match said {
            Said::Can(can) => {
                // Another device may have compacted it meanwhile, or written to it.
                let still = self.store.thread(thread).is_some_and(|thread| forgotten(thread, Time::now()).is_some());
                let asks = can && still && self.store.connected && written.is_free();
                self.composer.cold = Some(cold);
                let always = false;
                match self.sidebar.kept.cold {
                    kept::Cold::Ask if asks => self.composer.cold.as_mut()?.asks = true,
                    kept::Cold::Compact if asks => self.cold(ctx, Wish::Compact { always })?,
                    _ => self.cold(ctx, Wish::Send { always })?,
                }
            }
            Said::Behind(Ok(turn)) => {
                let mut prompt = written.leave();
                prompt.after_compaction = Some(turn);
                written.send(prompt, false);
                if here {
                    self.timeline.go_to_end();
                }
                if cold.goes && here {
                    self.go_on(self.shown);
                }
            }
            Said::Behind(Err(why)) => self.store.problems.say(why),
        }
        Some(())
    }
}
