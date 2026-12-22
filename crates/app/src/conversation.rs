//! The conversation on screen. Only the messages in view are laid out: of the others it knows a height, measured the last
//! time or guessed.

use crate::{
    app::Order,
    asks, markdown,
    sheet::{Look, Setter, Sheet, extent, meta, press},
    store::{Conversation, Message, Store},
    theme::{
        COLUMN, CONTROL, Face, LEADING_READING, RADIUS_BUBBLE, RADIUS_LG, RADIUS_SM, TEXT_META, TEXT_READING, Theme,
        icon,
    },
    tool,
    words::{local, span},
};
use api::{
    MessageId, ThreadId, Time,
    messages::{Part, Role},
    turns::{Turn, TurnStatus},
};
use egui::{Align2, Color32, CornerRadius, Id, Key, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use std::collections::{HashMap, HashSet};

/// A message nobody has seen yet is taken for this high.
const GUESS: f32 = 160.0;
const TOP: f32 = 20.0;
const BOTTOM: f32 = 27.0;
const GAP: f32 = 20.0;
/// Older messages are asked for when the first known one is this near.
const NEAR: usize = 8;

#[derive(Default)]
pub struct Timeline {
    thread: Option<ThreadId>,
    place: Place,
    laid: HashMap<MessageId, Laid>,
    /// The runs and calls a person opened.
    opened: HashSet<String>,
    /// The oldest message known when older ones were asked for.
    asked: Option<MessageId>,
    /// What everything was laid out for: the width, the density, light or dark, and the state of the font atlas.
    ground: (u32, u32, bool, u32),
    atlas: u32,
}

/// Where a person is in the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Place {
    /// At the end, and staying there as it grows.
    #[default]
    End,
    /// This item has its top there, from the top of the view.
    At(usize, f32),
}

#[derive(Default)]
struct Laid {
    revision: u64,
    height: f32,
    /// Gone once it is far from the screen: the height stays.
    sheet: Option<Sheet>,
    prose: HashMap<usize, Vec<markdown::Block>>,
}

/// What a message is laid out from, besides itself.
struct Scene<'a> {
    set: &'a Setter<'a>,
    store: &'a Store,
    open: &'a Conversation,
    width: f32,
}

impl Timeline {
    pub fn fold(&mut self, key: String) {
        if !self.opened.remove(&key) {
            self.opened.insert(key);
        }
        self.laid.values_mut().for_each(|laid| laid.revision = 0);
    }

    /// Whether a part of a message is open.
    pub fn is_open(&self, message: &str, part: usize) -> bool {
        self.opened.iter().any(|key| key.starts_with(message) && key.ends_with(&format!("/{part}")))
    }

    pub fn go_to_end(&mut self) {
        self.place = Place::End;
    }

    /// Older messages came before the known ones: the person stays where they are.
    pub fn shifted(&mut self, by: usize) {
        if let Place::At(item, _) = &mut self.place {
            *item += by;
        }
        // What was the first message no longer is, and is laid out for it.
        self.laid.values_mut().for_each(|laid| laid.revision = 0);
    }

    pub fn show(&mut self, ui: &mut Ui, set: &Setter, store: &Store, orders: &mut Vec<Order>) {
        let Some(open) = &store.open else { return };
        let view = ui.max_rect();
        let width = (view.width() - 40.0).min(COLUMN);
        let scene = Scene { set, store, open, width };
        if self.thread != Some(open.thread) {
            *self = Self { thread: Some(open.thread), atlas: self.atlas, ..Self::default() };
        }
        let ground = (width.to_bits(), ui.pixels_per_point().to_bits(), ui.visuals().dark_mode, self.atlas);
        if self.ground != ground {
            self.ground = ground;
            self.laid.values_mut().for_each(|laid| (laid.revision, laid.prose) = (0, HashMap::new()));
        }

        let tail = tail(&scene);
        let count = open.messages.len() + 1;
        let moved = self.moved(ui, view);
        let height = |this: &mut Self, item: usize| match open.messages.get(item) {
            Some(_) => this.height(&scene, item),
            None => tail.size.y + BOTTOM,
        };
        let mut place = self.place;
        let seen = arrange(&mut place, moved, count, view.height(), |item| height(self, item));
        self.place = place;

        let left = view.center().x - width / 2.0;
        for (item, top) in &seen {
            let at = pos2(left, view.top() + top);
            match open.messages.get(*item) {
                Some(message) => {
                    if let Some(sheet) = self.laid.get(&message.head.id).and_then(|laid| laid.sheet.as_ref()) {
                        sheet.draw(ui, Id::unique(message.head.id), at, orders);
                    }
                }
                None => tail.draw(ui, ui.scope_id().with("tail"), at, orders),
            }
        }
        if let Some((_, top)) = seen.iter().find(|(item, _)| *item + 1 == count)
            && open.speaks()
        {
            dots(ui, pos2(left + 24.0, view.top() + top - 5.0), set.theme.suggestion);
        }
        self.forget(open, &seen);
        self.bar(ui, view, open, &seen, tail.size.y);
        self.jump(ui, set, view);
        if let (Some(before), Some((first, _))) = (open.before, seen.first())
            && *first < NEAR
            && self.asked != Some(before)
        {
            self.asked = Some(before);
            orders.push(Order::Older(open.thread, before));
        }
        // What is laid out points into the atlas of glyphs, which egui empties at the next frame once it is this full.
        if ui.fonts(|fonts| fonts.font_atlas_fill_ratio()) > 0.8 {
            self.atlas += 1;
        }
    }

    /// How far a person scrolled since the last frame.
    fn moved(&self, ui: &Ui, view: Rect) -> f32 {
        let page = view.height() - 60.0;
        ui.input(|input| {
            let keys = input.num_presses(Key::PageUp) as f32 - input.num_presses(Key::PageDown) as f32;
            let over = input.pointer.hover_pos().is_some_and(|at| view.contains(at));
            keys * page + if over { input.smooth_scroll_delta.y } else { 0.0 }
        })
    }

    fn height(&mut self, scene: &Scene, item: usize) -> f32 {
        let message = &scene.open.messages[item];
        let laid = self.laid.entry(message.head.id).or_default();
        if laid.revision != message.revision || laid.sheet.is_none() {
            let before = item.checked_sub(1).map(|before| &scene.open.messages[before]);
            let sheet = lay(scene, message, before, &self.opened, &mut laid.prose);
            (laid.revision, laid.height, laid.sheet) = (message.revision, sheet.size.y, Some(sheet));
        }
        laid.height
    }

    /// Keeps the sheets around the screen, for a small move to cost nothing.
    fn forget(&mut self, open: &Conversation, seen: &[(usize, f32)]) {
        if self.laid.values().filter(|laid| laid.sheet.is_some()).count() < seen.len() + 24 {
            return;
        }
        let near: HashSet<MessageId> =
            seen.iter().filter_map(|(item, _)| Some(open.messages.get(*item)?.head.id)).collect();
        for (_, laid) in self.laid.iter_mut().filter(|(id, _)| !near.contains(id)) {
            (laid.sheet, laid.prose) = (None, HashMap::new());
        }
    }

    fn bar(&mut self, ui: &Ui, view: Rect, open: &Conversation, seen: &[(usize, f32)], tail: f32) {
        let known = |message: &Message| self.laid.get(&message.head.id).map_or(GUESS, |laid| laid.height);
        let heights: Vec<f32> = open.messages.iter().map(known).chain([tail + BOTTOM]).collect();
        let all: f32 = heights.iter().sum();
        let Some((first, top)) = seen.first() else { return };
        if all <= view.height() {
            return;
        }
        let above = heights[..*first].iter().sum::<f32>() - top;
        let track =
            Rect::from_min_max(pos2(view.right() - 9.0, view.top() + 3.0), view.right_bottom() - vec2(3.0, 3.0));
        let size = (view.height() / all * track.height()).max(28.0);
        let free = track.height() - size;
        let thumb = track.top() + (above / (all - view.height())).clamp(0.0, 1.0) * free;
        let held = ui.interact(track, ui.scope_id().with("bar"), Sense::drag());
        let color = if held.hovered() || held.dragged() { 0.45 } else { 0.25 };
        let rect = Rect::from_min_size(pos2(track.left() + 1.0, thumb), vec2(4.0, size));
        ui.painter().rect_filled(rect, 2, Theme::of(ui.ctx()).foreground.gamma_multiply(color));
        if let Some(at) = held.interact_pointer_pos().filter(|_| held.dragged()) {
            let mut to = ((at.y - track.top() - size / 2.0) / free).clamp(0.0, 1.0) * (all - view.height());
            let item = heights
                .iter()
                .position(|height| {
                    to -= height;
                    to < 0.0
                })
                .unwrap_or(heights.len() - 1);
            self.place = Place::At(item, -(to + heights[item]));
            ui.ctx().request_repaint();
        }
    }

    fn jump(&mut self, ui: &Ui, set: &Setter, view: Rect) {
        if self.place == Place::End {
            return;
        }
        let name = meta(set, set.words.jump, set.theme.foreground);
        let size = vec2(name.size().x + 43.0, 26.0);
        let rect = Rect::from_center_size(pos2(view.center().x, view.bottom() - 22.0), size);
        ui.painter().rect(rect, 13, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
        let arrow = set.icon(icon::ARROW_DOWN, 14.0, set.theme.muted);
        ui.painter().galley(
            pos2(rect.left() + 10.0, rect.center().y - arrow.size().y / 2.0),
            arrow,
            Color32::PLACEHOLDER,
        );
        ui.painter().galley(
            pos2(rect.left() + 30.0, rect.center().y - name.size().y / 2.0),
            name,
            Color32::PLACEHOLDER,
        );
        if press(ui, ui.scope_id().with("jump"), rect, set.words.jump, Look::Link, set.theme).clicked() {
            self.go_to_end();
        }
    }
}

/// Which items are in view, and where their tops are. `place` moves by `moved` and stays within what there is.
fn arrange(
    place: &mut Place,
    moved: f32,
    count: usize,
    view: f32,
    mut height: impl FnMut(usize) -> f32,
) -> Vec<(usize, f32)> {
    let last = count - 1;
    let (mut item, mut top) = match *place {
        Place::End if moved <= 0.0 => (last, view - height(last)),
        Place::End => (last, view - height(last) + moved),
        Place::At(item, top) => (item.min(last), top + moved),
    };
    // Twice at most: a place past the end starts again from the end.
    loop {
        while top > 0.0 && item > 0 {
            item -= 1;
            top -= height(item);
        }
        if item == 0 && top > 0.0 {
            top = 0.0;
        }
        let (mut seen, mut next, mut bottom) = (Vec::new(), item, top);
        while next < count && bottom < view {
            let size = height(next);
            if bottom + size > 0.0 {
                seen.push((next, bottom));
            }
            bottom += size;
            next += 1;
        }
        let short = view - bottom;
        if next == count && short >= 0.0 && !(item == 0 && top >= 0.0) {
            if short > 0.0 {
                (item, top) = (last, view - height(last));
                continue;
            }
            *place = Place::End;
        } else if next == count && short >= 0.0 {
            // Everything fits: there is no other place than the end.
            *place = Place::End;
        } else if let Some((first, top)) = seen.first() {
            *place = Place::At(*first, *top);
        }
        return seen;
    }
}

fn lay(
    scene: &Scene,
    message: &Message,
    before: Option<&Message>,
    opened: &HashSet<String>,
    prose: &mut HashMap<usize, Vec<markdown::Block>>,
) -> Sheet {
    let (set, width) = (scene.set, scene.width);
    let mut sheet = Sheet::default();
    let day = |message: &Message| local(message.head.created_at).date_naive();
    let mut top = match before {
        None => TOP,
        Some(_) => 0.0,
    };
    if before.is_none_or(|before| day(before) != day(message)) {
        top = divide(set, &mut sheet, message.head.created_at, top + 12.0, width);
    }
    let said = match message.head.role {
        Role::User => asked(set, message, width),
        Role::Assistant | Role::System => answered(scene, message, opened, prose),
    };
    sheet.place(&said, vec2(0.0, top));
    sheet.size.y += GAP;
    sheet
}

/// A new day: its name on a line across.
fn divide(set: &Setter, sheet: &mut Sheet, at: Time, top: f32, width: f32) -> f32 {
    let theme = set.theme;
    let name = set.line(set.words.day(at), Theme::text(Face::Title, TEXT_META, theme.foreground), f32::INFINITY);
    let pill = Rect::from_center_size(pos2(width / 2.0, top + 9.0), vec2(name.size().x + 26.0, 18.0));
    for (from, to) in [(0.0, pill.left() - 12.0), (pill.right() + 12.0, width)] {
        let line = Rect::from_min_max(pos2(from, pill.center().y - 0.5), pos2(to, pill.center().y + 0.5));
        sheet.fill(line, 0, theme.border, Color32::TRANSPARENT);
    }
    sheet.fill(pill, 9, theme.surface_2, theme.border);
    sheet.mark(Align2::CENTER_CENTER, pill.center(), name);
    top + 18.0 + 24.0
}

/// What the person said, in a bubble on their side.
fn asked(set: &Setter, message: &Message, width: f32) -> Sheet {
    let theme = set.theme;
    let mut words = Vec::new();
    for part in &message.parts {
        match part {
            Part::Text(text) => words.push(text.text.clone()),
            // Named rather than drawn.
            Part::Image(image) => words.push(image.alt.clone().unwrap_or(image.mime_type.clone())),
            Part::File(file) => words.push(file.name.clone().unwrap_or(file.mime_type.clone())),
            _ => {}
        }
    }
    let words = words.join("\n");
    let mut format = Theme::text(Face::Text, TEXT_READING, theme.foreground);
    format.line_height = Some(LEADING_READING);
    let room = width * 0.85 - 34.0;
    let galley = set.text(words.clone(), format, room);
    let size = extent(&galley, room) + vec2(34.0, 26.0);
    let bubble = Rect::from_min_size(pos2(width - size.x, 0.0), size);
    let mut sheet = Sheet::default();
    let corners = CornerRadius { se: RADIUS_SM, ..CornerRadius::same(RADIUS_BUBBLE) };
    sheet.fill(bubble, corners, theme.accent_soft, theme.accent_edge);
    sheet.text(bubble.min + vec2(17.0, 13.0), galley);

    let middle = bubble.bottom() + 14.0;
    let time = meta(set, set.words.moment(message.head.created_at), theme.muted);
    let left = width - 6.0 - time.size().x;
    sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), time);
    copy(set, &mut sheet, pos2(left - 21.0, middle), words);
    sheet.size.y = bubble.bottom() + 24.0;
    sheet
}

fn copy(set: &Setter, sheet: &mut Sheet, center: egui::Pos2, text: String) {
    let size = sheet.size;
    sheet.press(Rect::from_center_size(center, vec2(CONTROL, CONTROL)), set.words.copy, Look::Bare, Order::Copy(text));
    sheet.mark(Align2::CENTER_CENTER, center, set.icon(icon::COPY, 16.0, set.theme.muted));
    sheet.size = size.max(vec2(center.x, center.y));
}

/// What the agent said and did. Its last words are in a bubble once the turn is over.
fn answered(
    scene: &Scene,
    message: &Message,
    opened: &HashSet<String>,
    prose: &mut HashMap<usize, Vec<markdown::Block>>,
) -> Sheet {
    let Scene { set, store, open, width } = *scene;
    let theme = set.theme;
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let mut sheet = Sheet::default();
    // A page of older messages comes without its turns: the agent of the conversation spoke.
    let agent = turn.map(|turn| &turn.execution.provider_id).or(store.thread(open.thread).map(|row| &row.provider_id));
    if let Some(agent) = agent {
        let name = store.agent(agent);
        let initial: String = name.chars().take(1).collect();
        let initial = set.line(initial, Theme::text(Face::Title, 10.0, theme.muted), f32::INFINITY);
        sheet.mark(Align2::CENTER_CENTER, pos2(11.0, 10.0), initial);
        sheet.mark(Align2::LEFT_CENTER, pos2(24.0, 10.0), meta(set, name, theme.muted));
    }

    let quiet = |part: &Part| matches!(part, Part::Tool(_) | Part::Thinking(_));
    let shown = |part: &Part| !matches!(part, Part::Text(text) if text.text.trim().is_empty());
    let parts: Vec<(usize, &Part)> = message.parts.iter().enumerate().filter(|(_, part)| shown(part)).collect();
    let last = parts.last().map(|(index, _)| *index);
    let mut top = 28.0;
    for run in parts.chunk_by(|(_, one), (_, next)| quiet(one) && quiet(next)) {
        let (index, first) = run[0];
        let part = match first {
            Part::Text(text) => {
                let bubble = Some(index) == last && !message.streams();
                let ink = if bubble { theme.foreground } else { theme.muted };
                let said = markdown::prose(set, &text.text, width - 46.0, ink, prose.entry(index).or_default());
                let mut part = Sheet::default();
                let ground = Rect::from_min_size(pos2(0.0, 0.0), said.size + vec2(34.0, 26.0));
                if bubble {
                    let corners = CornerRadius { sw: RADIUS_SM, ..CornerRadius::same(RADIUS_BUBBLE) };
                    part.fill(ground, corners, theme.surface_2, theme.border);
                }
                part.size = ground.size();
                part.place(&said, vec2(17.0, 13.0));
                part
            }
            Part::Tool(_) | Part::Thinking(_) => tool::run(set, &message.head.id.to_string(), run, opened, width - 4.0),
            Part::Compaction { .. } => line(set, set.words.compacted, width),
            Part::Notice { detail, .. } => line(set, detail, width),
            Part::Error { message } => wrong(set, message, width - 4.0),
            Part::Question { text, answer: Some(answer), .. } => {
                let said = answer.as_ref().and_then(|answer| answer.text.clone()).unwrap_or_default();
                line(set, &format!("{text} {said}"), width)
            }
            // A permission and a question that wait have their own card; the rest has no words.
            _ => continue,
        };
        sheet.place(&part, vec2(4.0, top));
        top += part.size.y + 12.0;
    }
    sheet.size.y = top - 12.0;
    let last = |turn: &&Turn| {
        let last = open.messages.iter().rfind(|other| other.head.turn_id == turn.id);
        last.is_some_and(|last| last.head.id == message.head.id)
    };
    if let Some(turn) = turn.filter(last) {
        ended(set, &mut sheet, turn, message, width);
    }
    sheet
}

/// How a turn that is over went, under its last message.
fn ended(set: &Setter, sheet: &mut Sheet, turn: &Turn, message: &Message, width: f32) {
    let (Some(from), Some(to)) = (turn.started_at, turn.finished_at) else { return };
    let took = span(from, to);
    let said = match turn.status {
        TurnStatus::Stopped => set.words.stopped_after(&took),
        TurnStatus::Error => {
            // Most agents already said why, as a part.
            if !message.parts.iter().any(|part| matches!(part, Part::Error { .. })) {
                let why = wrong(set, turn.error.as_deref().unwrap_or_default(), width - 4.0);
                sheet.place(&why, vec2(4.0, sheet.size.y + 12.0));
            }
            format!("{} · {}", set.words.worked_for(&took), set.words.failed_at(&set.words.moment(to)))
        }
        TurnStatus::Done | TurnStatus::Queued | TurnStatus::Running => set.words.worked_for(&took),
    };
    let left = if turn.status == TurnStatus::Error { 4.0 } else { 0.0 };
    let said = meta(set, said, set.theme.muted);
    let (right, middle) = (left + said.size().x, sheet.size.y + 24.0);
    sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), said);
    let words = message.parts.iter().filter_map(|part| match part {
        Part::Text(text) if !text.text.trim().is_empty() => Some(&*text.text),
        _ => None,
    });
    let words: Vec<&str> = words.collect();
    if !words.is_empty() {
        copy(set, sheet, pos2(right + 31.0, middle), words.join("\n\n"));
    }
    sheet.size.y = middle + 12.0;
}

fn line(set: &Setter, text: &str, width: f32) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.text(pos2(4.0, 4.0), set.text(text, Theme::text(Face::Text, TEXT_META, set.theme.muted), width - 8.0));
    sheet
}

/// Why the agent stopped.
fn wrong(set: &Setter, why: &str, width: f32) -> Sheet {
    let theme = set.theme;
    let title = set.line(set.words.error_title, Theme::text(Face::Title, TEXT_META, theme.foreground), width);
    let why = set.text(why, Theme::text(Face::Text, TEXT_META, theme.muted), width - 50.0);
    let mut sheet = Sheet::default();
    let ground = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, why.size().y + 39.0));
    sheet.fill(ground, RADIUS_LG, theme.danger_soft, Color32::TRANSPARENT);
    sheet.mark(Align2::CENTER_CENTER, pos2(20.0, 19.0), set.icon(icon::ALERT, 16.0, theme.danger));
    sheet.mark(Align2::LEFT_CENTER, pos2(38.0, 19.0), title);
    sheet.text(pos2(38.0, 30.0), why);
    sheet
}

/// What follows the last message: what waits on the person, and how the turn goes.
fn tail(scene: &Scene) -> Sheet {
    let Scene { set, store, open, width } = *scene;
    let mut sheet = Sheet::default();
    let mut top = -GAP + 12.0;
    if open.speaks() {
        top += 29.0;
    }
    for asked in &open.permissions {
        let card = asks::permission(set, asked, width - 4.0);
        sheet.place(&card, vec2(4.0, top + 6.0));
        top += card.size.y + 18.0;
    }
    if let Some(turn) = open.running().filter(|_| !open.waits()) {
        let since = turn.started_at.unwrap_or(turn.queued_at);
        let took = span(since, Time::now());
        let phase = store
            .thread(open.thread)
            .and_then(|thread| thread.progress.as_ref())
            .filter(|progress| progress.turn_id == turn.id);
        let said = match phase.and_then(|progress| set.words.phase(progress.phase)) {
            Some(phase) => format!("{phase} · {took}"),
            None => set.words.working_for(&took),
        };
        sheet.mark(Align2::LEFT_CENTER, pos2(4.0, top + 24.0), meta(set, said, set.theme.muted));
        top += 36.0;
        // Until the next second.
        let into = (Time::now().0 - since.0).rem_euclid(1000);
        set.ctx.request_repaint_after(std::time::Duration::from_millis(1000 - into as u64));
    }
    // Nothing follows the last answer: its foot is closer to the box than another message would be.
    sheet.size.y = if top < 0.0 { 6.0 - BOTTOM } else { top };
    sheet
}

/// Three dots that breathe while an answer comes.
fn dots(ui: &Ui, at: egui::Pos2, color: Color32) {
    let time = ui.input(|input| input.time) as f32;
    for number in 0..3 {
        let breath = (time * 5.7 - number as f32 * 0.8).sin() * 0.3 + 0.7;
        ui.painter().circle_filled(at + vec2(number as f32 * 9.0, 0.0), 2.5, color.gamma_multiply(breath));
    }
    ui.ctx().request_repaint_after_secs(1.0 / 20.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(place: &mut Place, moved: f32, heights: &[f32]) -> Vec<(usize, f32)> {
        arrange(place, moved, heights.len(), 100.0, |item| heights[item])
    }

    #[test]
    fn it_stays_at_the_end_as_the_last_message_grows() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 0.0, &[80.0, 60.0]), [(0, -40.0), (1, 40.0)]);
        assert_eq!(seen(&mut place, 0.0, &[80.0, 90.0]), [(0, -70.0), (1, 10.0)]);
        assert_eq!(place, Place::End);
    }

    #[test]
    fn a_person_who_scrolled_up_is_not_moved_by_what_comes() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 30.0, &[80.0, 90.0]), [(0, -40.0), (1, 40.0)]);
        assert_eq!(seen(&mut place, 0.0, &[80.0, 900.0]), [(0, -40.0), (1, 40.0)], "an answer grew");
        let Place::At(item, top) = place else { panic!("not at the end") };
        place = Place::At(item + 2, top);
        let older = seen(&mut place, 0.0, &[50.0, 50.0, 80.0, 900.0]);
        assert_eq!(older, [(2, -40.0), (3, 40.0)], "older messages came");
    }

    #[test]
    fn it_stops_at_both_ends_and_comes_back_to_the_last() {
        let mut place = Place::End;
        assert_eq!(seen(&mut place, 500.0, &[80.0, 90.0])[0], (0, 0.0));
        assert_eq!(seen(&mut place, -500.0, &[80.0, 90.0]), [(0, -70.0), (1, 10.0)]);
        assert_eq!(place, Place::End);
        assert_eq!(seen(&mut place, 5.0, &[20.0, 30.0]), [(0, 0.0), (1, 20.0)], "what fits starts at the top");
        assert_eq!(place, Place::End);
    }

    #[test]
    fn only_what_is_in_view_is_measured() {
        let mut measured = 0;
        arrange(&mut Place::End, 0.0, 10_000, 100.0, |_| {
            measured += 1;
            50.0
        });
        assert!(measured < 10, "{measured}");
    }
}
