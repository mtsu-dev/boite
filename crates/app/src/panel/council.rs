//! The councils a conversation asked: how each model stands, and the scores it gave.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, Shown, View},
    order::State,
    sheet::{Act, Sign},
    theme::icon,
};
use api::council::{Changed, CloseRound, Council, CouncilParams, List, ListParams, OwnParams, Status, Stop};
use client::Told;
use egui::Ui;

#[derive(Default)]
pub struct Councils {
    page: Page,
    revision: u64,
    known: Option<Result<Vec<Council>, String>>,
}

impl Pane for Councils {
    fn ask(&mut self, asks: &Asks) {
        asks.ask::<Self, List>(ListParams { thread_id: Some(asks.thread) }, |pane, known, _| {
            pane.known = Some(known.map(|known| known.councils));
            pane.revision += 1;
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.is::<Changed>() {
            self.ask(asks);
        }
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        self.page.show(ui, view, self.revision, orders, |rows| match &self.known {
            Some(Ok(known)) if known.is_empty() => rows.none(view.set.words.no_council()),
            Some(Ok(known)) => known.iter().rev().for_each(|council| one(rows, view, council)),
            other => rows.missing(other.as_ref().and_then(|known| known.as_ref().err())),
        });
    }
}

fn one(rows: &mut Rows, view: &View, council: &Council) {
    let (words, theme) = (view.set.words, view.set.theme);
    let busy = matches!(council.status, Status::Running | Status::Waiting);
    let (council_id, thread_id) = (council.id, council.parent_thread_id);
    let stop = Order::call::<Stop>(OwnParams { council_id: council_id.to_string(), thread_id: Some(thread_id) });
    let close = Order::call::<CloseRound>(CouncilParams { council_id: council_id.to_string() });
    let tools = [
        (icon::CHECK, words.close_round().to_string(), Act::Does(close)),
        (icon::SQUARE, words.stop().to_string(), Act::Does(stop)),
    ];
    rows.row(Row {
        mark: Some(Mark::Icon(icon::COUNCIL, theme.muted)),
        title: council.request.lines().next().unwrap_or_default().into(),
        under: council.note.clone().unwrap_or_else(|| words.ago(council.created_at)),
        state: Some(match council.status {
            Status::Running | Status::Waiting => State::Works,
            Status::Done => State::Rests,
            Status::Stopped => State::Stopped,
            Status::Failed => State::Failed,
        }),
        since: busy.then_some(council.created_at),
        order: Some(Order::Show(Shown::Thread(council.salon_thread_id))),
        tools: tools.into_iter().filter(|_| busy).collect(),
        tip: council.request.chars().take(600).collect(),
        ..Row::default()
    });
    for member in &council.members {
        let scores = member.scores.iter().flatten().map(|score| format!("{score}/10"));
        rows.row(Row {
            mark: Some(Mark::Sign(Sign::Agent(member.provider_id.clone(), member.name.clone()))),
            title: member.name.clone(),
            after: [member.effort.clone(), member.brief()].into_iter().flatten().collect::<Vec<_>>().join(", "),
            end: scores.collect::<Vec<_>>().join(", "),
            state: member.pending.then_some(State::Works),
            order: member.thread_id.map(|thread| Order::Show(Shown::Thread(thread))),
            depth: 1,
            ..Row::default()
        });
    }
}
