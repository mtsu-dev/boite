//! The councils a conversation asked: how each model stands, the scores it gave, what it wrote, and a line to write to
//! all of them.

use super::{
    Asks, Pane,
    page::{self, Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, Shown, View},
    order::State,
    sheet::{Act, Sign},
    texts::{STOP, Text},
    theme::icon,
};
use api::{
    CouncilId,
    council::{
        AUTHOR, Changed, CloseRound, Council, CouncilParams, Get, List, OWNER, OwnParams, Post, Status, Stop, Write,
        WriteParams,
    },
    threads::AboutParams,
};
use client::Told;
use egui::{Rect, Ui, UiBuilder, vec2};
use std::collections::HashMap;

const NO_COUNCIL: Text = Text("No council in this conversation", "Aucun conseil dans cette conversation");
const CLOSE_ROUND: Text = Text("Close the round", "Clore le tour");

#[derive(Default)]
pub struct Councils {
    page: Page,
    revision: u64,
    known: Option<Result<Vec<Council>, String>>,
    /// What was said in each.
    posts: HashMap<CouncilId, Vec<Post>>,
    written: String,
}

impl Councils {
    /// Reads what was said in one of them.
    fn read(asks: &Asks, id: CouncilId) {
        asks.ask::<Self, Get>(CouncilParams { council_id: id.to_string() }, move |pane, whole, _| {
            if let Ok(whole) = whole {
                pane.posts.insert(id, whole.posts);
                pane.revision += 1;
            }
        });
    }
}

impl Pane for Councils {
    fn ask(&mut self, asks: &Asks) {
        asks.ask::<Self, List>(AboutParams { thread_id: Some(asks.thread) }, |pane, known, asks| {
            known.iter().flat_map(|known| &known.councils).for_each(|council| Self::read(asks, council.id));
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
        let known = self.known.as_ref().and_then(|known| known.as_ref().ok());
        // Only one that still sits reads what is written to it.
        let sits = known.and_then(|known| known.iter().find(|council| is_sitting(council))).map(|council| council.id);
        let foot = if sits.is_some() { 50.0 } else { 0.0 };
        let (list, foot) = ui.max_rect().split_top_bottom_at_y(ui.max_rect().bottom() - foot);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            self.page.show(ui, view, self.revision, orders, |rows| match &self.known {
                Some(Ok(known)) if known.is_empty() => rows.none(view.set.words.say(NO_COUNCIL)),
                Some(Ok(known)) => known.iter().for_each(|council| {
                    one(rows, view, council);
                    let posts = self.posts.get(&council.id).into_iter().flatten();
                    posts.for_each(|post| said(rows, view, council, post));
                }),
                other => rows.missing(other.as_ref().and_then(|known| known.as_ref().err())),
            });
        });
        let Some(id) = sits else { return };
        let place = Rect::from_center_size(foot.center(), foot.size() - vec2(20.0, 16.0));
        if page::field(ui, view.set, place, (icon::PENCIL, view.set.words.say(WRITE)), &mut self.written) {
            let text = std::mem::take(&mut self.written);
            orders.push(Order::tell::<Write>(WriteParams { council_id: id.to_string(), text, id: None }));
        }
    }
}

const WRITE: Text = Text("Write to the members", "Écrire aux membres");
const YOU: Text = Text("You", "Vous");
const ROUND: Text = Text("Round {}", "Tour {}");

const fn is_sitting(council: &Council) -> bool {
    matches!(council.status, Status::Running | Status::Waiting)
}

/// What a member or the person wrote: who, in which round, and its first lines.
fn said(rows: &mut Rows, view: &View, council: &Council, post: &Post) {
    let words = view.set.words;
    let member = council.members.iter().find(|member| member.id == post.author);
    let name = match (member, &*post.author) {
        (Some(member), _) => member.name.as_str(),
        (None, OWNER) => words.say(YOU),
        (None, AUTHOR) => view.store.thread(council.parent_thread_id).map_or("", |thread| &thread.title),
        (None, _) => "Boite",
    };
    let sign = member.map(|member| Mark::Sign(Sign::Agent(member.provider_id.clone(), member.name.clone())));
    rows.row(Row {
        mark: Some(sign.unwrap_or(Mark::Icon(icon::LETTER, view.set.theme.muted))),
        title: name.into(),
        after: words.fill(ROUND, post.round),
        end: words.ago(post.created_at),
        ..Row::default()
    });
    rows.quote(&post.id, name, &post.text);
}

fn one(rows: &mut Rows, view: &View, council: &Council) {
    let (words, theme) = (view.set.words, view.set.theme);
    let busy = is_sitting(council);
    let (council_id, thread_id) = (council.id, council.parent_thread_id);
    let stop = Order::tell::<Stop>(OwnParams { council_id: council_id.to_string(), thread_id: Some(thread_id) });
    let close = Order::tell::<CloseRound>(CouncilParams { council_id: council_id.to_string() });
    let tools = [
        (icon::CHECK, words.say(CLOSE_ROUND).to_string(), Act::Does(close)),
        (icon::SQUARE, words.say(STOP).to_string(), Act::Does(stop)),
    ];
    rows.row(Row {
        mark: Some(Mark::Icon(icon::COUNCIL, theme.muted)),
        title: council.request.lines().next().unwrap_or_default().into(),
        under: council.note.clone().unwrap_or_default(),
        end: words.ago(council.created_at),
        state: Some(match council.status {
            Status::Running | Status::Waiting => State::Works,
            Status::Done => State::Rests,
            Status::Stopped => State::Stopped,
            Status::Failed => State::Failed,
        }),
        since: busy.then_some(council.created_at),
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
