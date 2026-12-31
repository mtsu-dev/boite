//! The prompts of a conversation at its left side, a bar each: all of them, those that were not read yet too. They stay
//! where they are under the pointer, which has the one it is at say what it was, and goes there.

use crate::{
    app::late,
    motion::takes,
    sheet::{Setter, ring},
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
    Color32, CornerRadius, CursorIcon, EventFilter, Id, Key, LayerId, Order as Layer, PointerButton, Pos2, Rect,
    Role::Button, Sense, StrokeKind, Ui, WidgetInfo, pos2, text::TextWrapping, vec2,
};
use serde_json::Value;

const PICTURE_SAID: Text = Text("Image sent with the prompt", "Image envoyée avec le message");

/// The room it needs beside the column.
pub const WIDE: f32 = 32.0;
/// From one bar to the next while there is room for them all, and the least there is between two that are seen apart.
const STEP: f32 = 8.0;
const LEAST: f32 = 5.0;
/// What stays free over the first one and under the last, and how far past them the pointer is still on them.
const EDGE: f32 = 60.0;
const PAST: f32 = 6.0;
/// How many of them the longest one takes along, and how fast it follows the pointer, for a second.
const WAVE: f32 = 0.85;
const QUICK: f32 = 24.0;

#[derive(Default)]
pub struct Rail {
    /// The bar that is the longest, on its way to the one that the pointer is at.
    peak: Option<f32>,
    /// The prompt that the keyboard is at.
    keyed: Option<usize>,
    /// Each prompt with what it says, and what they were read from: the first message that is known here, the last prompt,
    /// how many there are of them, and how many the core named.
    all: Vec<(MessageId, String)>,
    of: Option<(Option<MessageId>, Option<MessageId>, usize, usize)>,
}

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

/// The places of the prompts, from the first to the last. They share the bars where these would touch.
struct Bars {
    top: f32,
    tall: f32,
    count: usize,
}

impl Bars {
    /// There are two of them at least.
    fn new(view: Rect, count: usize) -> Self {
        let tall = ((count - 1) as f32 * STEP).min(view.height() - EDGE * 2.0);
        Self { top: view.center().y - tall / 2.0, tall, count }
    }

    /// How many bars there are.
    fn bars(&self) -> usize {
        self.count.min((self.tall / LEAST) as usize + 1)
    }

    /// The bar of a prompt.
    fn bar(&self, prompt: usize) -> usize {
        ((prompt * (self.bars() - 1)) as f32 / (self.count - 1) as f32).round() as usize
    }

    /// The middle of one of so many, bars or prompts.
    fn place(&self, one: usize, of: usize) -> f32 {
        self.top + self.tall * one as f32 / (of - 1) as f32
    }

    /// The prompt that is the nearest.
    fn at(&self, y: f32) -> usize {
        (((y - self.top) / self.tall).clamp(0.0, 1.0) * (self.count - 1) as f32).round() as usize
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
        if count < 2 || view.height() < EDGE * 2.0 + STEP * 4.0 {
            return None;
        }
        let bars = Bars::new(view, count);
        let before = count - here.len();
        let goes = goal.and_then(|goal| self.all.iter().position(|(id, _)| *id == goal));
        let read = here.iter().rposition(|(item, _)| *item <= first).map(|read| before + read);
        let read = goes.or(read).unwrap_or(before.saturating_sub(1));

        let ground = Rect::from_x_y_ranges(
            view.left() + 4.0..=view.left() + WIDE,
            bars.top - PAST..=bars.top + bars.tall + PAST,
        );
        let id = Id::unique("rail").with(open.thread);
        let strip = ui.interact(ground, id, Sense::click_and_drag());
        // Held from the press on: a button that stays still for long is no click, and asks for no frame that would make it
        // a drag. A finger that rests asks for a menu elsewhere, and holds nothing from there on. There is none here.
        if strip.is_pointer_button_down_on() || strip.long_touched() {
            ui.ctx().set_dragged_id(id);
        }
        // It says the one that a held button is over, until it is released there.
        let is_on = strip.hovered() || strip.is_pointer_button_down_on() || strip.drag_stopped();
        let pointer = ui.input(|input| input.pointer.interact_pos()).filter(|at| is_on && ground.contains(*at));
        let pointed = pointer.map(|at| bars.at(at.y));
        self.keyed = strip.has_focus().then(|| step(ui, id, self.keyed.unwrap_or(read), count));
        if self.keyed.is_some() {
            // It takes the keyboard off, and does not stop the turn.
            late::closes(ui.ctx());
            let moves = ui.input(|input| input.pointer.is_moving() || input.pointer.any_pressed());
            self.keyed = pointed.filter(|_| moves).or(self.keyed);
        }
        let aimed = self.keyed.or(pointed);
        let said = |prompt: usize| Some(&*self.all[prompt].1).filter(|text| !text.is_empty());
        let said = |prompt| said(prompt).unwrap_or_else(|| set.words.say(PICTURE_SAID));
        let named = aimed.unwrap_or(read);
        strip.widget_info(|| {
            WidgetInfo::labeled(Button, ui.is_enabled(), set.words.go_to_message(named + 1, said(named)))
        });

        let lens = ui.ctx().animate_bool_with_time(id, aimed.is_some(), takes(ui.ctx(), 0.15));
        self.peak = follow(ui, self.peak.filter(|_| lens > 0.0), aimed.map(|aimed| bars.bar(aimed)));
        for bar in 0..bars.bars() {
            let far = self.peak.map_or(f32::INFINITY, |peak| (bar as f32 - peak) / WAVE);
            let is = |prompt| bars.bar(prompt) == bar;
            let from = pos2(view.left() + 10.0, bars.place(bar, bars.bars()));
            line(ui, set.theme, from, (-far * far / 2.0).exp() * lens, (aimed.is_some_and(is), is(read)));
        }
        if let Some(aimed) = aimed {
            let at = pos2(ground.right() + 8.0, bars.place(aimed, count));
            if strip.has_focus() {
                ring(
                    ui,
                    Rect::from_min_max(pos2(ground.left(), at.y - 5.0), pos2(ground.right(), at.y + 5.0)),
                    set.theme,
                );
            }
            preview(ui, set, at, view.bottom(), aimed + 1, said(aimed));
        }
        if pointed.is_some() {
            ui.set_cursor_icon(CursorIcon::PointingHand);
        }
        let to = if strip.clicked_by(PointerButton::Primary) || strip.drag_stopped_by(PointerButton::Primary) {
            pointed
        } else {
            strip.clicked().then_some(named)
        };
        to.map(|to| {
            strip.surrender_focus();
            self.all[to].0
        })
    }
}

/// Brings the longest bar nearer to the one that is aimed at. It is there at once when none was.
fn follow(ui: &Ui, peak: Option<f32>, aimed: Option<usize>) -> Option<f32> {
    let (Some(from), Some(to)) = (peak, aimed.map(|aimed| aimed as f32)) else {
        return peak.or(aimed.map(|aimed| aimed as f32));
    };
    if takes(ui.ctx(), 1.0) == 0.0 || (to - from).abs() < 0.02 {
        return Some(to);
    }
    ui.ctx().request_repaint();
    Some(from + (to - from) * (1.0 - (-QUICK * ui.input(|input| input.stable_dt)).exp()))
}

/// Where the keys bring the keyboard from a prompt.
fn step(ui: &Ui, id: Id, prompt: usize, count: usize) -> usize {
    let vertical_arrows = true;
    let filter = EventFilter { vertical_arrows, ..<_>::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    ui.input(|input| {
        // With one of those they go to another conversation.
        if input.modifiers.any() {
            return prompt;
        }
        let (up, down) = (input.num_presses(Key::ArrowUp), input.num_presses(Key::ArrowDown));
        let from = if input.key_pressed(Key::Home) { 0 } else { prompt };
        let from = if input.key_pressed(Key::End) { count } else { from };
        (from + down).saturating_sub(up).min(count - 1)
    })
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

/// `near` goes from 0 to 1 as the pointer comes. The prompt that is read is longer.
fn line(ui: &Ui, theme: &Theme, from: Pos2, near: f32, (hot, here): (bool, bool)) {
    let wide = if here { 16.0 + 6.0 * near } else { 10.0 + 12.0 * near };
    let ink = match (here, hot) {
        (true, _) => theme.accent,
        (false, true) => theme.foreground,
        (false, false) => theme.muted.gamma_multiply(0.45 + 0.55 * near),
    };
    ui.painter().rect_filled(Rect::from_min_size(from - vec2(0.0, 1.0), vec2(wide, 2.0)), 1, ink);
}

/// What the person said, in the bubble it has in the conversation, over what is at the `bottom`.
fn preview(ui: &Ui, set: &Setter, at: Pos2, bottom: f32, number: usize, text: &str) {
    let theme = set.theme;
    let count = set.line(format!("{number:02}"), Theme::text(Face::Mono, TEXT_META, theme.accent_text), f32::INFINITY);
    let mut job =
        egui::text::LayoutJob::single_section(text.into(), Theme::text(Face::Text, TEXT_BODY, theme.foreground));
    job.wrap = TextWrapping { max_width: 330.0 - count.size().x, max_rows: 3, ..TextWrapping::default() };
    let text = set.job(job);
    let size = vec2(count.size().x + 10.0 + text.size().x, text.size().y) + vec2(28.0, 20.0);
    let place = Rect::from_min_size(pos2(at.x, (at.y - 21.0).min(bottom - size.y - 8.0)), size);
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

    /// However many there are: none is out of the view, the pointer finds each at its place, and two bars never touch.
    #[test]
    fn every_prompt_has_its_place() {
        for count in COUNTS {
            let bars = bars(count);
            for prompt in 0..count {
                let place = bars.place(prompt, count);
                assert!((40.0 + EDGE..=660.0 - EDGE).contains(&place), "{count} {prompt}: {place}");
                assert_eq!(bars.at(place), prompt, "{count}");
                let bar = bars.place(bars.bar(prompt), bars.bars());
                assert!((bar - place).abs() <= LEAST, "{count} {prompt}: its bar is at {bar} and not at {place}");
            }
            let apart = bars.place(1, bars.bars()) - bars.top;
            assert!((LEAST..=STEP).contains(&apart), "{count}: {apart}");
            assert_eq!((bars.at(0.0), bars.at(700.0)), (0, count - 1));
        }
    }
}
