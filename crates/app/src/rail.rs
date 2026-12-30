//! The prompts of a conversation at its left side, a bar each. It opens under the pointer, says what each of them was and
//! goes there. What is far from the one that is read is in a group.

use crate::{
    app::Order,
    menu,
    motion::takes,
    sheet::{Look, Setter, press},
    store::{Conversation, Message},
    texts::Text,
    theme::{Face, RADIUS_BUBBLE, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    MessageId,
    messages::{Part, Role},
};
use egui::{
    Color32, CornerRadius, Id, LayerId, Order as Layer, Pos2, Rect, ScrollArea, StrokeKind, Ui, Vec2, pos2,
    text::TextWrapping, vec2,
};

const MESSAGES_BETWEEN: Text = Text("Browse {} messages", "Parcourir {} messages");
const OLDER_MESSAGES: Text = Text("Load earlier messages", "Charger les messages précédents");
const RAIL_BEFORE: Text = Text("Show earlier messages in the rail", "Afficher les messages précédents dans le rail");
const RAIL_AFTER: Text = Text("Show later messages in the rail", "Afficher les messages suivants dans le rail");
const PICTURE_SAID: Text = Text("Image sent with the prompt", "Image envoyée avec le message");

/// The room it needs beside the column.
pub const WIDE: f32 = 32.0;
/// From one bar to the next, at rest and open.
const CLOSED: f32 = 6.0;
const OPEN: f32 = 14.0;
const CHEVRON: f32 = 20.0;
/// How many prompts a chevron goes past.
const PAGE: usize = 7;

#[derive(Default)]
pub struct Rail {
    /// The prompt in its middle, while a person looks elsewhere than where they read.
    pan: Option<usize>,
    /// Open, around where the pointer came in: the bars then stay, so that none goes away from it.
    open: bool,
    anchor: f32,
    /// What each prompt says, and which ones they are: their first, their last and how many.
    said: Vec<String>,
    of: Option<(MessageId, MessageId, usize)>,
}

/// A prompt, or all those from one to another.
type Span = (usize, usize);

/// What a prompt says, on one line.
fn said(set: &Setter, message: &Message) -> String {
    let text = message
        .parts
        .iter()
        .filter_map(|part| if let Part::Text(text) = part { Some(crate::web::points::shown(text)) } else { None });
    let text = text.flat_map(str::split_whitespace).take(60).collect::<Vec<_>>().join(" ");
    if text.is_empty() { set.words.say(PICTURE_SAID).into() } else { text }
}

impl Rail {
    /// Draws it. `first` is the first item in view. Returns the item to go to.
    pub fn show(
        &mut self,
        ui: &Ui,
        set: &Setter,
        view: Rect,
        open: &Conversation,
        first: usize,
        orders: &mut Vec<Order>,
    ) -> Option<usize> {
        // Its room is under a pointer, at the edge that a finger pulls to go back.
        if crate::phone::is_on(ui.ctx()) {
            return None;
        }
        let prompts = open.messages.iter().enumerate().filter(|(_, message)| message.head.role == Role::User);
        let prompts: Vec<(usize, &Message)> = prompts.collect();
        let (first_one, last_one) = (prompts.first()?.1.head.id, prompts.last()?.1.head.id);
        if prompts.len() < 2 && open.before.is_none() {
            return None;
        }
        let of = Some((first_one, last_one, prompts.len()));
        if self.of != of {
            (self.of, self.said) = (of, prompts.iter().map(|(_, message)| said(set, message)).collect());
        }
        let read = prompts.iter().rposition(|(item, _)| *item <= first).unwrap_or_default();
        let spans = spans(prompts.len(), self.pan.unwrap_or(read));
        let rest = spans.len() as f32 * CLOSED;
        let top = view.center().y - rest / 2.0;
        let id = Id::unique("rail").with(open.thread);

        let grown = CHEVRON + if self.open { spans.len() as f32 * (OPEN - CLOSED) } else { 0.0 };
        let ground =
            Rect::from_min_max(pos2(view.left() + 4.0, top - grown), pos2(view.left() + WIDE, top + rest + grown));
        let over = ui.rect_contains_pointer(ground).then(|| ui.input(|input| input.pointer.hover_pos())).flatten();
        let held = ui.memory(|memory| memory.focused());
        let focused = spans.iter().position(|span| Some(id.with(span.0)) == held);
        let point = over.map(|at| at.y - top).or_else(|| focused.map(|slot| (slot as f32 + 0.5) * CLOSED));
        match point {
            Some(point) if !self.open => self.anchor = point.clamp(0.0, rest),
            Some(_) => {}
            None => self.pan = None,
        }
        self.open = point.is_some();
        let time = takes(ui.ctx(), 0.2);
        let (around, anchor) = (ui.ctx().animate_bool_with_time(id, self.open, time), self.anchor);
        let center = |slot: usize| {
            let still = (slot as f32 + 0.5) * CLOSED;
            top + still + (still - anchor) * (OPEN / CLOSED - 1.0) * around
        };
        let ends = (center(0) - OPEN / 2.0, center(spans.len() - 1) + OPEN / 2.0);
        self.chevrons(ui, set, open, (&spans, read, prompts.len()), (ground.center().x, ends), orders);

        let mut to = None;
        for (slot, span) in spans.iter().enumerate() {
            let middle = pos2(ground.left(), center(slot));
            let size = vec2(ground.width(), CLOSED + (OPEN - CLOSED) * around);
            let place = Rect::from_min_size(middle - vec2(0.0, size.y / 2.0), size);
            let near = point.map_or(0.0, |at| (-((top + at - middle.y) / (OPEN * 1.4)).powi(2) / 2.0).exp()) * around;
            let (number, text) = (span.0 + 1, &self.said[span.0]);
            let many = span.1 > span.0;
            let name = if many {
                set.words.fill(MESSAGES_BETWEEN, span.1 - span.0 + 1)
            } else {
                set.words.go_to_message(number, text)
            };
            let pressed = press(ui, id.with(span.0), place, &name, Look::Drawn, set.theme);
            let hot = pressed.hovered() || pressed.has_focus();
            let here = (span.0..=span.1).contains(&read) && !many;
            bar(ui, set.theme, middle + vec2(6.0, 0.0), near, (hot, here, many));
            if many {
                menu::under(&pressed, |ui| to = to.or(group(ui, set, (&prompts, &self.said), *span)));
            } else if pressed.clicked() {
                to = Some(prompts[span.0].0);
                pressed.surrender_focus();
            } else if hot {
                preview(ui, set, pos2(ground.right() + 8.0, middle.y), number, text);
            }
        }
        to
    }

    /// Over the bars and under them, once some are in a group or older ones are not known here.
    fn chevrons(
        &mut self,
        ui: &Ui,
        set: &Setter,
        open: &Conversation,
        (spans, read, count): (&[Span], usize, usize),
        (middle, ends): (f32, (f32, f32)),
        orders: &mut Vec<Order>,
    ) {
        let hidden = |span: Option<&Span>| span.is_some_and(|(first, last)| last > first);
        let (before, after) = (hidden(spans.get(1)), hidden(spans.iter().rev().nth(1)));
        if !before && !after && open.before.is_none() {
            return;
        }
        let from = self.pan.unwrap_or(read);
        let older = open.before.filter(|_| !before);
        let ways = [
            (ends.0 - CHEVRON / 2.0, icon::CHEVRON_UP, before || older.is_some(), from.saturating_sub(PAGE)),
            (ends.1 + CHEVRON / 2.0, icon::CHEVRON_DOWN, after, (from + PAGE).min(count - 1)),
        ];
        for (at, mark, on, to) in ways {
            let name = match (mark, older) {
                (icon::CHEVRON_UP, Some(_)) => set.words.say(OLDER_MESSAGES),
                (icon::CHEVRON_UP, None) => set.words.say(RAIL_BEFORE),
                _ => set.words.say(RAIL_AFTER),
            };
            let place = Rect::from_center_size(pos2(middle, at), vec2(28.0, CHEVRON));
            let ink = if on { set.theme.muted } else { set.theme.faint };
            let sign = set.icon(mark, 14.0, ink);
            ui.painter().galley(place.center() - sign.size() / 2.0, sign, ink);
            if !on || !press(ui, Id::unique(name), place, name, Look::Bare, set.theme).on_hover_text(name).clicked() {
                continue;
            }
            match older.filter(|_| mark == icon::CHEVRON_UP) {
                Some(older) => orders.push(Order::Older(open.thread, older)),
                None => self.pan = Some(to),
            }
        }
    }
}

/// Both ends, the ones around the prompt that is read, and between them the rest in groups.
fn spans(count: usize, read: usize) -> Vec<Span> {
    if count <= 13 {
        return (0..count).map(|prompt| (prompt, prompt)).collect();
    }
    // Eleven places wherever it is: moving it moves nothing under the pointer.
    let (first, last) = match read.min(count - 1) {
        ..=4 => (1, 8),
        read if read + 5 >= count => (count - 9, count - 2),
        read => (read - 3, read + 3),
    };
    let mut spans = vec![(0, 0)];
    spans.extend((first > 1).then_some((1, first - 1)));
    spans.extend((first..=last).map(|prompt| (prompt, prompt)));
    spans.extend((last < count - 2).then_some((last + 1, count - 2)));
    spans.push((count - 1, count - 1));
    spans
}

/// `near` goes from 0 to 1 as the pointer comes. The prompt that is read is longer, a group is dotted.
fn bar(ui: &Ui, theme: &Theme, from: Pos2, near: f32, (hot, here, many): (bool, bool, bool)) {
    let wide = if here { 16.0 + 6.0 * near } else { 10.0 + 12.0 * near };
    let ink = match (here, hot) {
        (true, _) => theme.accent,
        (false, true) => theme.foreground,
        (false, false) => theme.muted.gamma_multiply(0.45 + 0.55 * near),
    };
    let place = Rect::from_min_size(from - vec2(0.0, 1.0), vec2(wide, 2.0));
    if !many {
        ui.painter().rect_filled(place, 1, ink);
        return;
    }
    for dot in 0..(wide / 4.0).ceil() as usize {
        let dot = Rect::from_min_size(place.min + vec2(dot as f32 * 4.0, 0.0), Vec2::splat(2.0));
        ui.painter().rect_filled(dot, 0, ink);
    }
}

/// The prompts of a group, to choose from.
fn group(ui: &mut Ui, set: &Setter, (prompts, said): (&[(usize, &Message)], &[String]), span: Span) -> Option<usize> {
    let mut to = None;
    ScrollArea::vertical().max_height(264.0).show(ui, |ui| {
        for number in span.0..=span.1 {
            if menu::numbered(ui, set, number + 1, &said[number]) {
                to = Some(prompts[number].0);
            }
        }
    });
    to
}

/// What the person said, in the bubble it has in the conversation.
fn preview(ui: &Ui, set: &Setter, at: Pos2, number: usize, text: &str) {
    let theme = set.theme;
    let count = set.line(format!("{number:02}"), Theme::text(Face::Mono, TEXT_META, theme.accent_text), f32::INFINITY);
    let mut job =
        egui::text::LayoutJob::single_section(text.into(), Theme::text(Face::Text, TEXT_BODY, theme.foreground));
    job.wrap = TextWrapping { max_width: 330.0 - count.size().x, max_rows: 3, ..TextWrapping::default() };
    let text = set.job(job);
    let size = vec2(count.size().x + 10.0 + text.size().x, text.size().y) + vec2(28.0, 20.0);
    let place = Rect::from_min_size(at - vec2(0.0, 21.0), size);
    let painter = ui.ctx().layer_painter(LayerId::new(Layer::Tooltip, Id::unique("said")));
    let corners = CornerRadius { sw: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
    painter.rect(place, corners, theme.said, Theme::hairline(theme.said.blend(theme.accent_edge)), StrokeKind::Inside);
    painter.galley(place.min + vec2(14.0, 10.0), count.clone(), Color32::PLACEHOLDER);
    painter.galley(place.min + vec2(24.0 + count.size().x, 10.0), text, Color32::PLACEHOLDER);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_far_from_the_prompt_that_is_read_is_in_a_group() {
        assert_eq!(spans(3, 1), [(0, 0), (1, 1), (2, 2)]);
        for (read, groups) in [(0, vec![(9, 38)]), (20, vec![(1, 16), (24, 38)]), (39, vec![(1, 30)])] {
            let spans = spans(40, read);
            let many: Vec<_> = spans.iter().copied().filter(|(first, last)| last > first).collect();
            assert_eq!(many, groups);
            assert!(spans.contains(&(read, read)), "the one that is read has its bar");
            assert!(spans.windows(2).all(|two| two[0].1 + 1 == two[1].0), "none is missing: {spans:?}");
        }
    }
}
