//! What this agent and those of other conversations wrote to each other: a part for each of them, the last that wrote
//! first.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row},
};
use crate::{
    app::{Order, Shown, View},
    theme::icon,
};
use api::{
    letters::{End, Letter},
    talk::{Changed, Get, Of, Talk},
};
use client::Told;
use egui::Ui;

/// A conversation this one writes with, and what went between them: true for what was sent.
struct Other<'a> {
    thread: &'a End,
    title: &'a str,
    letters: Vec<(&'a Letter, bool)>,
}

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
            let mut others: Vec<Other> = Vec::new();
            for letter in talk.messages.iter().rev().map(|seen| &seen.letter) {
                let mine = letter.from.thread_id == talk.own.thread_id;
                let (other, title) = if mine {
                    (&letter.to.thread_id, &letter.to_title)
                } else {
                    (&letter.from.thread_id, &letter.from.title)
                };
                match others.iter_mut().find(|known| known.thread == other) {
                    Some(known) => known.letters.push((letter, mine)),
                    None => others.push(Other { thread: other, title, letters: vec![(letter, mine)] }),
                }
            }
            for Other { thread, title, letters } in others {
                if !rows.section(title, letters.len()) {
                    continue;
                }
                let here = thread.thread().filter(|id| view.store.thread(*id).is_some());
                for (letter, mine) in letters {
                    let (mark, way) = if mine {
                        (icon::ARROW_UP, words.sent_to())
                    } else {
                        (icon::ARROW_DOWN, words.received_from())
                    };
                    rows.row(Row {
                        mark: Some(Mark::Icon(mark, theme.muted)),
                        title: way.into(),
                        after: title.into(),
                        end: words.ago(letter.created_at),
                        order: here.map(|id| Order::Show(Shown::Thread(id))),
                        tip: format!("{way} {title}, {}", words.moment(letter.created_at)),
                        ..Row::default()
                    });
                    rows.quote(&letter.id, way, &letter.text);
                }
            }
        });
    }
}
