//! What a mochi has in hand, stacked in one line under its card: how many conversations, how many of them need the
//! person and how many are at work. A press unfolds them.

use crate::{
    app::{Seat, Shown, View},
    card::signs::work,
    motion::glide,
    order::{Row, State},
    sheet::{Look, Setter, ink, press},
    sidebar::fold::{INDENT, caret},
    state,
    texts::{FAILED, NEEDS_YOU, Text, WORKING_WORD},
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
};
use api::MochiId;
use egui::{Galley, Id, Rect, Response, StrokeKind, Ui, pos2, vec2};
use std::sync::Arc;

const ONE: Text = Text("1 conversation", "1 conversation");
const MANY: Text = Text("{} conversations", "{} conversations");

/// All of it, then the one on top. The others show by their edges, each narrower than the one over it.
pub const TALL: f32 = 36.0;
const TOP: f32 = 30.0;
const EDGE: f32 = 3.0;
const LESS: f32 = 7.0;
/// Before what it counts, around a mark, and at its end.
const GAP: f32 = 12.0;
const MARK: f32 = 16.0;
const INSET: f32 = 10.0;

pub fn id((seat, mochi): (Seat, MochiId)) -> Id {
    Id::unique(("mochi", seat, mochi)).with("stack")
}

/// How many are so, and in what words.
struct Tells {
    state: State,
    count: usize,
    word: Arc<Galley>,
    number: Arc<Galley>,
}

impl Tells {
    fn of(set: &Setter, rows: &[Row]) -> Vec<Self> {
        let fails = !rows.iter().any(|row| row.state == State::Waits);
        let (needs, says) = if fails { (State::Failed, FAILED) } else { (State::Waits, NEEDS_YOU) };
        let all = [
            (needs, rows.iter().filter(|row| row.needs()).count(), says, Face::Title, state::color(set.theme, needs)),
            (
                State::Works,
                rows.iter().filter(|row| row.state.is_busy()).count(),
                WORKING_WORD,
                Face::Text,
                set.theme.muted,
            ),
        ];
        let told = all.into_iter().filter(|(_, count, ..)| *count > 0);
        told.map(|(state, count, says, face, ink)| {
            let word =
                set.line(set.words.say(says), Theme::text(Face::Text, TEXT_META, set.theme.muted), f32::INFINITY);
            let number = set.line(count.to_string(), Theme::text(face, TEXT_META, ink), f32::INFINITY);
            Self { state, count, word, number }
        })
        .collect()
    }

    fn wide(&self, worded: bool) -> f32 {
        let word = if worded { self.word.size().x + 5.0 } else { 0.0 };
        GAP + MARK + word + self.number.size().x
    }
}

/// Draws that of the mochi with this name.
pub fn show(ui: &Ui, view: &View, (id, name): (Id, &str), (rows, open): (&[Row], bool), place: Rect) -> Response {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let top = place.with_max_y(place.top() + TOP);
    let spread = glide(ui.ctx(), id.with("spread"), if open { 0.0 } else { EDGE });
    for nth in (1..rows.len().min(3)).rev() {
        let (nth, line) = (nth as f32, Theme::hairline(theme.border));
        let under = top.translate(vec2(0.0, nth * spread)).shrink2(vec2(nth * LESS, 0.0));
        let seen = ui.clip_rect().intersect(place.with_min_y(top.bottom() + (nth - 1.0) * spread));
        ui.painter().with_clip_rect(seen).rect(under, RADIUS_MD, theme.hover, line, StrokeKind::Inside);
    }
    let many = if rows.len() == 1 { words.say(ONE).into() } else { words.fill(MANY, rows.len()) };
    let tells = Tells::of(set, rows);
    let told = tells.iter().map(|one| format!(", {} {}", one.word.text(), one.count)).collect::<String>();
    let said = words.either(format!("{name}: {many}{told}"), format!("{name}\u{a0}: {many}{told}"));
    let pressed = press(ui, id, top, &said, Look::Drawn, theme);
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    // Folded, it stands for the one on screen that it has.
    let (front, shown) = (view.machines.front, view.machines.shown());
    let is_on = !open && rows.iter().any(|row| row.seat == front && shown == Shown::Thread(row.thread));
    let ground = if is_on || pressed.hovered() { theme.active } else { theme.hover };
    ui.painter().rect(top, RADIUS_MD, ground, Theme::hairline(theme.border), StrokeKind::Inside);
    let (own, middle) = (if is_on { theme.foreground } else { ink(ui, &pressed, theme) }, top.center().y);
    caret(ui, set, (id, 12.0), pos2(top.left() + 14.0, middle), (open, own));
    let mut left = top.left() + INDENT;
    let room = top.right() - INSET - left;
    let marks = tells.iter().map(|one| one.wide(false)).sum::<f32>();
    let many = set.line(many, Theme::text(Face::Medium, TEXT_META, own), room - marks);
    ui.painter().galley(pos2(left, middle - many.size().y / 2.0), many.clone(), own);
    // Where there is no room for the words, the marks alone say it: those of the rows.
    let worded = tells.iter().map(|one| one.wide(true)).sum::<f32>() <= room - many.size().x;
    left = top.right() - INSET - tells.iter().map(|one| one.wide(worded)).sum::<f32>();
    for one in tells {
        left += GAP;
        match one.state {
            State::Works => work(ui, theme, pos2(left + 5.0, middle), false),
            _ => state::mark(ui, set, one.state, pos2(left + 5.0, middle)),
        }
        left += MARK;
        if worded {
            ui.painter().galley(pos2(left, middle - one.word.size().y / 2.0), one.word.clone(), theme.muted);
            left += one.word.size().x + 5.0;
        }
        ui.painter().galley(pos2(left, middle - one.number.size().y / 2.0), one.number.clone(), theme.muted);
        left += one.number.size().x;
    }
    pressed.on_hover_text(said)
}
