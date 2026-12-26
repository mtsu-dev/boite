//! What is done with a message for a conversation that its provider forgot: it goes, or behind a summary, or stays.

use super::{App, Order, Shown};
use crate::{
    composer::cold::{Cold, Said, Wish, forgotten, stands},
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
                cold.asks = false;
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
        let cold = self.composer.cold.take().filter(|cold: &Cold| cold.thread == thread)?;
        let written = self.composer.drafts.of(Shown::Thread(thread));
        if !stands(&cold, self.shown, written) {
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
                self.timeline.go_to_end();
                if cold.goes {
                    self.go_on(self.shown);
                }
            }
            Said::Behind(Err(why)) => self.store.problems.say(why),
        }
        Some(())
    }
}
