//! The prompts of a conversation at its left side, a bar each: all of them, those that were not read yet too. They open
//! under the pointer, say what each of them was and go there.

use crate::{
    motion::takes,
    sheet::{Look, Setter, press},
    store::{Conversation, Message},
    texts::Text,
    theme::{Face, RADIUS_BUBBLE, TEXT_BODY, TEXT_META, Theme},
};
use api::{
    MessageId, TurnId,
    messages::{Part, Role},
    turns::Operation,
};
use egui::{
    Color32, CornerRadius, EventFilter, Id, Key, LayerId, Order as Layer, Pos2, Rect, StrokeKind, Ui, pos2,
    text::TextWrapping, vec2,
};
use serde_json::Value;

const PICTURE_SAID: Text = Text("Image sent with the prompt", "Image envoyée avec le message");

/// The room it needs beside the column.
pub const WIDE: f32 = 32.0;
/// From one bar to the next, at rest and open, while there is room for them all.
const CLOSED: f32 = 6.0;
const OPEN: f32 = 14.0;
/// What stays free over the first one and under the last.
const EDGE: f32 = 20.0;
/// How much of the room those that are open take when there is none to open them all.
const OPENED: f32 = 0.4;
/// How many of them on each side of the one that is read the keyboard goes to first.
const NEAR: usize = 6;
/// How fast they go where they belong, for a second.
const QUICK: f32 = 18.0;

#[derive(Default)]
pub struct Rail {
    /// The middle of each bar, on its way to its place, and the room they had.
    at: Vec<f32>,
    bars: Option<Bars>,
    /// The bar that they are open around, and where that one is asked to be.
    around: Option<Around>,
    /// Each prompt with what it says, and what they were read from: the first message that is known here, the last prompt,
    /// how many there are of them, and how many the core named.
    all: Vec<(MessageId, String)>,
    of: Option<(Option<MessageId>, Option<MessageId>, usize, usize)>,
}

type Around = (usize, f32);

/// Whether a person wrote it: not work that another conversation gave, nor one more round of a goal or of a loop, nor what
/// asked for a compaction in an older Boite.
fn is_written(message: &Message, packs: &[TurnId]) -> bool {
    let is_own = |part: &Part| {
        let Part::Text(text) = part else { return true };
        text.activity.is_none_or(|turn| turn.iteration <= 1) && text.more.get("startedBy").is_none_or(Value::is_null)
    };
    message.head.role == Role::User && message.parts.iter().all(is_own) && !packs.contains(&message.head.turn_id)
}

/// What a prompt says, on one line.
fn said(message: &Message) -> String {
    let text = message
        .parts
        .iter()
        .filter_map(|part| if let Part::Text(text) = part { Some(crate::web::points::shown(text)) } else { None });
    text.flat_map(str::split_whitespace).take(60).collect::<Vec<_>>().join(" ")
}

/// The bars and the room there is for them, from top to bottom.
#[derive(Clone, Copy, PartialEq)]
struct Bars {
    top: f32,
    bottom: f32,
    count: usize,
}

/// Those `over` one of them and `under` it are open too. The others stay close to each other, all of them in view.
struct Open {
    focus: usize,
    middle: f32,
    over: usize,
    under: usize,
    tight: f32,
}

impl Bars {
    const fn new(view: Rect, count: usize) -> Self {
        Self { top: view.min.y + EDGE, bottom: view.max.y - EDGE, count }
    }

    const fn room(&self) -> f32 {
        self.bottom - self.top
    }

    /// From one to the next at rest.
    fn step(&self) -> f32 {
        (self.room() / self.count as f32).min(CLOSED)
    }

    /// The middle of one at rest: they are around the middle of the room.
    fn rest(&self, bar: usize) -> f32 {
        f32::midpoint(self.top, self.bottom) + (bar as f32 + 0.5 - self.count as f32 / 2.0) * self.step()
    }

    /// How many open on each side of one.
    fn reach(&self) -> usize {
        let most = self.room() / OPEN;
        if self.count as f32 <= most { self.count } else { ((most * OPENED / 2.0) as usize).max(1) }
    }

    fn open(&self, (focus, at): Around) -> Open {
        let last = self.count - 1;
        let (over, under) = (focus.min(self.reach()), (last - focus).min(self.reach()));
        let closed = last - over - under;
        let left = self.room() - (over + under + 1) as f32 * OPEN;
        let tight = (left / closed.max(1) as f32).clamp(0.0, CLOSED);
        let least = self.top + (focus - over) as f32 * tight + (over as f32 + 0.5) * OPEN;
        let most = self.bottom - (last - focus - under) as f32 * tight - (under as f32 + 0.5) * OPEN;
        Open { focus, middle: at.min(most).max(least), over, under, tight }
    }

    /// Around which they open for a pointer that is there. They stay while it goes from one that is open to another, and
    /// go along with it past the last of those.
    fn follow(&self, around: Option<Around>, at: f32) -> Around {
        let mut around = around.unwrap_or_else(|| {
            let bar = (at - self.rest(0)) / self.step();
            (bar.round().clamp(0.0, (self.count - 1) as f32) as usize, at)
        });
        let reach = self.reach();
        for _ in 0..self.count {
            let open = self.open(around);
            let bar = open.bar(at).min(self.count - 1);
            around = if bar > open.focus + open.under {
                (bar - reach, at - reach as f32 * OPEN)
            } else if bar < open.focus - open.over {
                (bar + reach, at + reach as f32 * OPEN)
            } else {
                break;
            };
        }
        around
    }
}

impl Open {
    fn place(&self, bar: usize) -> f32 {
        let (away, side, way) =
            if bar < self.focus { (self.focus - bar, self.over, -1.0) } else { (bar - self.focus, self.under, 1.0) };
        let far = match away.checked_sub(side + 1) {
            None => away as f32 * OPEN,
            Some(closed) => (side as f32 + 0.5) * OPEN + (closed as f32 + 0.5) * self.tight,
        };
        self.middle + way * far
    }

    /// Which one is there.
    fn bar(&self, at: f32) -> usize {
        let far = (at - self.middle).abs();
        let side = if at < self.middle { self.over } else { self.under };
        let past = far - (side as f32 + 0.5) * OPEN;
        let away = if past <= 0.0 { (far / OPEN).round() as usize } else { side + 1 + (past / self.tight) as usize };
        if at < self.middle { self.focus.saturating_sub(away) } else { self.focus.saturating_add(away) }
    }
}

impl Rail {
    /// Draws it. `first` is the first item in view, `goal` the message that is on its way there, and `given` whether the
    /// conversation begins with work from another one. Returns the message to go to.
    pub fn show(
        &mut self,
        ui: &Ui,
        set: &Setter,
        view: Rect,
        open: &Conversation,
        (first, goal, given): (usize, Option<MessageId>, bool),
    ) -> Option<MessageId> {
        // Those that are not known here come a moment later: a few bars that become a hundred would jump.
        if open.before.is_some() && open.prompts.is_none() {
            return None;
        }
        let is_given = |item: usize| given && item == 0 && open.before.is_none();
        let packs = open.turns.iter().filter(|turn| turn.execution.operation == Some(Operation::Compact));
        let packs: Vec<_> = packs.map(|turn| turn.id).collect();
        let here = open.messages.iter().enumerate();
        let here: Vec<_> = here.filter(|(item, message)| is_written(message, &packs) && !is_given(*item)).collect();
        let last = here.last().map(|(_, message)| message.head.id);
        let of =
            (open.messages.first().map(|first| first.head.id), last, here.len(), open.prompts.iter().flatten().count());
        if self.of.replace(of) != Some(of) {
            self.all = all(open, &here);
        }
        let count = self.all.len();
        let bars = Bars::new(view, count);
        if count < 2 || bars.room() < OPEN * 4.0 {
            return None;
        }
        let before = count - here.len();
        let goes = goal.and_then(|goal| self.all.iter().position(|(id, _)| *id == goal));
        let read = here.iter().rposition(|(item, _)| *item <= first).map(|read| before + read);
        let read = goes.or(read).unwrap_or(before.saturating_sub(1));

        let id = Id::unique("rail").with(open.thread);
        let held = ui.memory(|memory| memory.focused());
        let focused = held.and_then(|held| (0..count).find(|bar| id.with(bar) == held));
        if let Some(bar) = focused {
            step(ui, id, bar, count);
        }
        // Those that are open stay so when one more comes.
        self.around = self.around.filter(|(focus, _)| *focus < count);
        let over = self.over(ui, view, bars);
        self.around = match (over, focused) {
            (Some(at), _) => Some(bars.follow(self.around, at)),
            (None, Some(bar)) => Some((bar, bars.rest(bar))),
            (None, None) => None,
        };
        let opened = self.around.map(|around| bars.open(around));
        self.go(ui, bars, opened.as_ref());
        let around = ui.ctx().animate_bool_with_time(id, opened.is_some(), takes(ui.ctx(), 0.2));
        let at = over.or_else(|| opened.as_ref().map(|open| open.middle));
        // The pointer goes to those that are open, the keyboard to a few of them, and with its arrows to all.
        let hands = match opened.filter(|_| over.is_some()) {
            Some(open) => open.focus - open.over..=open.focus + open.under,
            None => read.saturating_sub(NEAR)..=read + NEAR,
        };

        let (mut to, mut drawn) = (None, f32::NEG_INFINITY);
        for (bar, (message, text)) in self.all.iter().enumerate() {
            let middle = self.at[bar];
            let edge = |other: Option<&f32>| other.map_or(OPEN, |other| (other - middle).abs()).min(OPEN) / 2.0;
            let (over, under) = (edge(bar.checked_sub(1).map(|bar| &self.at[bar])), edge(self.at.get(bar + 1)));
            let near = at.map_or(0.0, |at| (-((at - middle) / (OPEN * 1.4)).powi(2) / 2.0).exp()) * around;
            let mut hot = false;
            if hands.contains(&bar) || focused == Some(bar) {
                let place = Rect::from_x_y_ranges(left(view), middle - over..=middle + under);
                let text = if text.is_empty() { set.words.say(PICTURE_SAID) } else { text };
                let name = set.words.go_to_message(bar + 1, text);
                let pressed = press(ui, id.with(bar), place, &name, Look::Drawn, set.theme);
                hot = pressed.hovered() || pressed.has_focus();
                if pressed.clicked() {
                    to = Some(*message);
                    pressed.surrender_focus();
                } else if hot {
                    preview(ui, set, pos2(place.right() + 8.0, middle), bar + 1, text);
                }
            }
            // Of those that share a line of the screen, one shows.
            if hot || bar == read || middle - drawn >= 1.9 {
                line(ui, set.theme, pos2(view.left() + 10.0, middle), (near, over + under), (hot, bar == read));
                drawn = middle;
            }
        }
        to
    }

    /// Where the pointer is when it is over them.
    fn over(&self, ui: &Ui, view: Rect, bars: Bars) -> Option<f32> {
        let opened = self.around.map(|around| bars.open(around));
        let end = |bar| opened.as_ref().map_or_else(|| bars.rest(bar), |open| open.place(bar));
        let ground = Rect::from_x_y_ranges(left(view), end(0) - CLOSED..=end(bars.count - 1) + CLOSED);
        ui.rect_contains_pointer(ground).then(|| ui.input(|input| input.pointer.hover_pos()))?.map(|at| at.y)
    }

    /// Brings each of them nearer to its place. They are there at once when they were not on screen, or in another room.
    fn go(&mut self, ui: &Ui, bars: Bars, opened: Option<&Open>) {
        let was = self.bars.replace(bars).filter(|was| (was.top, was.bottom) == (bars.top, bars.bottom));
        let known = if takes(ui.ctx(), 1.0) == 0.0 { 0 } else { was.map_or(0, |was| was.count) };
        let part = 1.0 - (-QUICK * ui.input(|input| input.stable_dt)).exp();
        let mut moves = false;
        self.at.resize(bars.count, 0.0);
        for (bar, at) in self.at.iter_mut().enumerate() {
            let place = opened.map_or_else(|| bars.rest(bar), |open| open.place(bar));
            let is_near = bar >= known || (place - *at).abs() < 0.2;
            *at = if is_near { place } else { *at + (place - *at) * part };
            moves |= !is_near;
        }
        if moves {
            ui.ctx().request_repaint();
        }
    }
}

/// The arrows go from the bar that has the keyboard to those beside it.
fn step(ui: &Ui, id: Id, bar: usize, count: usize) {
    let vertical_arrows = true;
    let filter = EventFilter { vertical_arrows, ..<_>::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id.with(bar), filter));
    let (up, down) = ui.input(|input| (input.num_presses(Key::ArrowUp), input.num_presses(Key::ArrowDown)));
    let to = (bar + down).saturating_sub(up).min(count - 1);
    if to != bar {
        ui.memory_mut(|memory| memory.request_focus(id.with(to)));
    }
}

/// How far from the side a bar is pressed.
fn left(view: Rect) -> egui::Rangef {
    egui::Rangef::new(view.left() + 4.0, view.left() + WIDE)
}

/// All the prompts: those that the core named and that are not known here, then those that are.
fn all(open: &Conversation, here: &[(usize, &Message)]) -> Vec<(MessageId, String)> {
    // Once all is known here, what the core named may be gone since.
    let named = open.prompts.as_deref().filter(|_| open.before.is_some()).unwrap_or_default();
    let is_here = |id: MessageId| here.iter().any(|(_, message)| message.head.id == id);
    let before = named.iter().take_while(|prompt| !is_here(prompt.id));
    let before = before.map(|prompt| (prompt.id, prompt.text.clone()));
    before.chain(here.iter().map(|(_, message)| (message.head.id, said(message)))).collect()
}

/// `near` goes from 0 to 1 as the pointer comes. The prompt that is read is longer. Many of them are thin.
fn line(ui: &Ui, theme: &Theme, from: Pos2, (near, tall): (f32, f32), (hot, here): (bool, bool)) {
    let wide = if here { 16.0 + 6.0 * near } else { 10.0 + 12.0 * near };
    let ink = match (here, hot) {
        (true, _) => theme.accent,
        (false, true) => theme.foreground,
        (false, false) => theme.muted.gamma_multiply(0.45 + 0.55 * near),
    };
    let thick = if here || hot { 2.0 } else { (tall / 2.0).clamp(1.0, 2.0) };
    ui.painter().rect_filled(Rect::from_min_size(from - vec2(0.0, thick / 2.0), vec2(wide, thick)), 1, ink);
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

    const COUNTS: [usize; 8] = [2, 20, 41, 42, 60, 150, 300, 1000];

    fn bars(count: usize) -> Bars {
        Bars::new(Rect::from_min_max(pos2(0.0, 40.0), pos2(1000.0, 660.0)), count)
    }

    /// However many there are, and whichever the pointer comes to: none is out of the view, they are in their order, and
    /// that one can be pressed.
    #[test]
    fn every_bar_is_in_view_and_can_be_pressed() {
        for count in COUNTS {
            let bars = bars(count);
            for bar in 0..count {
                let around = bars.follow(None, bars.rest(bar));
                let open = bars.open(around);
                let places: Vec<_> = (0..count).map(|bar| open.place(bar)).collect();
                assert!(places.windows(2).all(|two| two[0] < two[1]), "{count} {bar}: {places:?}");
                assert!(places[0] >= bars.top && places[count - 1] <= bars.bottom, "{count} {bar}: {places:?}");
                let at = places[bar];
                assert_eq!(bars.follow(Some(around), at), around, "{count} {bar}: they stay while it goes there");
                for by in [-OPEN * 0.4, 0.0, OPEN * 0.4] {
                    assert_eq!(open.bar(at + by), bar, "{count}");
                }
            }
        }
    }

    /// The pointer that goes down passes all of them, and never comes back to one it has passed.
    #[test]
    fn they_go_along_with_the_pointer() {
        for count in COUNTS {
            let bars = bars(count);
            let (mut around, mut at, mut last) = (None, bars.rest(0), 0);
            while at <= bars.bottom {
                let open = bars.open(*around.insert(bars.follow(around, at)));
                let bar = open.bar(at).min(count - 1);
                assert!(bar >= last && open.focus + open.under >= bar, "{count}: {bar} after {last}, at {at}");
                (last, at) = (bar, at + 0.5);
            }
            assert_eq!(last, count - 1);
        }
    }
}
