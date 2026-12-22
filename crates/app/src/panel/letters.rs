//! What this agent and those of other conversations wrote to each other, the last first.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row},
};
use crate::{
    app::{Order, Shown, View},
    theme::icon,
};
use api::talk::{Changed, Get, Of, Talk};
use client::Told;
use egui::Ui;

#[derive(Default)]
pub struct Letters {
    page: Page,
    revision: u64,
    talk: Option<Result<Talk, String>>,
}

impl Pane for Letters {
    fn ask(&mut self, asks: &Asks) {
        asks.ask::<Self, Get>(Of { thread_id: asks.thread }, |pane, talk, _| {
            pane.talk = Some(talk);
            pane.revision += 1;
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.read::<Changed>().is_ok_and(|changed| changed.thread_id == asks.thread) {
            self.ask(asks);
        }
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (words, theme) = (view.set.words, view.set.theme);
        self.page.show(ui, view, self.revision, orders, |rows| {
            let talk = match &self.talk {
                Some(Ok(talk)) => talk,
                other => return rows.missing(other.as_ref().and_then(|talk| talk.as_ref().err())),
            };
            if talk.messages.is_empty() {
                return rows.none(words.no_letters());
            }
            for seen in talk.messages.iter().rev() {
                let letter = &seen.letter;
                let mine = letter.from.thread_id == talk.own.thread_id;
                let (mark, way, other, title) = if mine {
                    (icon::ARROW_UP, words.sent_to(), letter.to.thread_id, &letter.to_title)
                } else {
                    (icon::ARROW_DOWN, words.received_from(), letter.from.thread_id, &letter.from.title)
                };
                rows.row(Row {
                    mark: Some(Mark::Icon(mark, theme.muted)),
                    title: title.clone(),
                    end: words.ago(letter.created_at),
                    order: view.store.thread(other).map(|_| Order::Show(Shown::Thread(other))),
                    tip: format!("{way} {title}, {}", words.moment(letter.created_at)),
                    ..Row::default()
                });
                rows.quote(&letter.id, way, &letter.text);
            }
        });
    }
}
