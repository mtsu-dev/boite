//! The second line of a row: the mochi that has it in hand, its project and its machine, when it comes back, its pull
//! request and its branch.

use crate::{
    app::{Order, Reached, Shown, View},
    card::signs::label,
    cut,
    mochis::hand,
    order::{Row, State, asleep_until},
    pages::roster,
    phone,
    sheet::{Look, press},
    theme::{Face, Theme, icon},
};
use api::{Time, pulls::PullState, threads::Thread};
use egui::{Color32, Galley, Id, Pos2, Rect, Stroke, Ui, pos2, vec2};
use std::sync::Arc;

const SIZE: f32 = 12.0;
/// Between two of them, and between a sign and its word.
const GAP: f32 = 12.0;
const STEP: f32 = 16.0;

struct Line<'a> {
    ui: &'a Ui,
    view: &'a View<'a>,
    id: Id,
    left: f32,
    right: f32,
    middle: f32,
}

/// Draws it from the left edge of the titles. The face of a mochi stands under the mark of the provider.
pub fn show(ui: &Ui, view: &View, thread: &Thread, row: &Row, rect: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let mochi = row.mochi.and_then(|id| hand::known(view.store, id));
    let left = rect.left() + if mochi.is_some() { 7.0 } else { 33.0 };
    let mut line =
        Line { ui, view, id: super::id_of(row), left, right: rect.right() - 10.0, middle: rect.top() + 47.0 };
    let lit = view.shown == Shown::Thread(thread.id) || row.state == State::Waits;
    if let Some(mochi) = mochi {
        orders.extend(mochi.portrait.sized(ui, pos2(line.left + 7.0, line.middle), 7.0, lit).map(Order::Portrait));
        line.left += 19.0;
        let name = line.text(&mochi.name, theme.subtle);
        line.word(name, 0.4);
    }
    let back = asleep_until(thread, Time::now()).map(|until| line.text(&set.words.back(until), theme.subtle));
    let pull = view.store.pull(thread.id);
    let tells = row.tells(view);
    let branch = thread.branch.as_ref().filter(|_| back.is_none() && (row.placed || tells || pull.is_some()));
    if let Some(project) = thread.project_id.filter(|_| row.placed).and_then(|id| view.store.project(id)) {
        let ends = tells || branch.is_some() || pull.is_some() || back.is_some();
        line.sign(icon::FOLDER, theme.subtle);
        let name = line.text(&project.name, theme.subtle);
        line.word(name, if ends { 0.5 } else { 1.0 });
    }
    if tells {
        line.machine();
    }
    if let Some(back) = back {
        line.sign(icon::ALARM, theme.subtle);
        line.word(back, 1.0);
    }
    if let Some(badge) = pull {
        line.pull(thread, badge, orders);
    }
    let Some(branch) = branch else { return };
    let name = line.text(branch, theme.subtle);
    let from = (line.right - name.size().x).max(line.left + STEP);
    if from < line.right - 30.0 {
        line.left = from - STEP;
        line.sign(icon::BRANCH, theme.subtle);
        line.word(name, 1.0);
    }
}

impl Line<'_> {
    fn text(&self, text: &str, ink: Color32) -> Arc<Galley> {
        self.view.set.line(text, Theme::text(Face::Text, SIZE, ink), f32::INFINITY)
    }

    /// A sign before its word.
    fn sign(&mut self, sign: char, ink: Color32) {
        let sign = self.view.set.icon(sign, SIZE, ink);
        self.ui.painter().galley(pos2(self.left, self.middle - sign.size().y / 2.0), sign, ink);
        self.left += STEP;
    }

    /// A word, in this share of what is left of the line at most.
    fn word(&mut self, word: Arc<Galley>, most: f32) {
        let wide = word.size().x.min((self.right - self.left).max(0.0) * most);
        let room = Rect::from_min_max(pos2(self.left, self.middle - 10.0), pos2(self.left + wide, self.middle + 10.0));
        cut::title(self.ui, word, room);
        self.left = room.right() + GAP;
    }

    fn machine(&mut self) {
        let (all, seat, theme) = (self.view.machines, self.view.seat, self.view.set.theme);
        let reached = all.reached(seat);
        let (ink, name) = (if reached == Reached::Ready { theme.subtle } else { theme.danger }, all.name(seat));
        let at = Pos2::new(self.left, self.middle);
        self.sign(roster::sign_of(all, seat), ink);
        // A finger has no tooltip: the name is written, then its state when it is out of reach.
        if phone::is_on(self.ui.ctx()) {
            let name = self.text(name, theme.subtle);
            self.word(name, 0.4);
            if reached != Reached::Ready {
                let state = self.text(self.view.set.words.say(reached.word()), theme.muted);
                self.word(state, 0.5);
            }
            return;
        }
        let said = match reached {
            Reached::Ready => name.into(),
            _ => format!("{name} · {}", self.view.set.words.say(reached.word())),
        };
        label(self.ui, self.id.with("machine"), Rect::from_min_size(at - vec2(0.0, 9.0), vec2(SIZE, 18.0)), &said);
        self.left += GAP - (STEP - SIZE);
    }

    /// The pull request, which opens in the browser.
    fn pull(&mut self, thread: &Thread, badge: &api::pulls::Badge, orders: &mut Vec<Order>) {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let failing = super::is_failing(thread, badge.number);
        let (mark, ink) = match badge.state {
            PullState::Open if failing => (icon::PULL_FAILING, theme.pull_open),
            PullState::Open => (icon::PULL_OPEN, theme.pull_open),
            PullState::Merged => (icon::PULL_MERGED, theme.accent_text),
            PullState::Closed => (icon::PULL_CLOSED, theme.pull_closed),
        };
        let mut format = Theme::text(Face::Medium, SIZE, ink);
        format.underline = Stroke::new(1.0, ink.gamma_multiply(0.45));
        let number = set.line(format!("#{}", badge.number), format, f32::INFINITY);
        let from = pos2(self.left, self.middle - 10.0);
        let link = Rect::from_min_size(from, vec2(STEP + number.size().x, 20.0));
        self.sign(mark, ink);
        self.ui.painter().galley(pos2(self.left, self.middle - number.size().y / 2.0), number, ink);
        let said = set.words.pull(badge.number, badge.state, failing);
        if press(self.ui, self.id.with("pull"), link.expand(2.0), &said, Look::Link, theme)
            .on_hover_text(&said)
            .clicked()
        {
            orders.push(Order::Visit(badge.url.clone()));
        }
        self.left = link.right() + GAP;
    }
}
