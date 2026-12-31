//! The prompts of a conversation at its left side, a bar each: those that are known here, so the last ones at first, then
//! the older ones as a person goes up to them. They stay where they are under the pointer, which has the one it is at say
//! what it was and what came of it, and goes there. The arrows over and under them go from one prompt to the next.

use crate::{
    app::late,
    mochis::chats,
    motion::takes,
    said::asked::answers,
    sheet::{self, Look, Setter, press, ring},
    store::{Conversation, Message},
    texts::Text,
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_BODY, Theme, icon},
};
use api::{
    MessageId, TurnId,
    messages::{Part, Role},
    turns::{Operation, unmarked},
};
use egui::{
    Color32, CursorIcon, EventFilter, Id, Key, LayerId, Order as Layer, PointerButton, Pos2, Rect, Role::Button, Sense,
    StrokeKind, Ui, Vec2, WidgetInfo, pos2, text::TextWrapping, vec2,
};
use serde_json::Value;
use std::ops::Range;

const PICTURE_SAID: Text = Text("Image sent with the prompt", "Image envoyée avec le message");
const PREVIOUS: Text = Text("Previous prompt", "Message précédent");
const NEXT: Text = Text("Next prompt", "Message suivant");

/// The room it needs beside the column.
pub const WIDE: f32 = 32.0;
/// How many of them there are at least, those that are on a page that was not read yet too. All of a long conversation
/// would be a wall where nobody finds one.
const FEW: usize = 10;
/// From one bar to the next while there is room for them all, and the least there is between two that are seen apart.
const STEP: f32 = 8.0;
const LEAST: f32 = 5.0;
/// What stays free over the first one and under the last, for what the pointer has them say, and how tall they may be all
/// the same in a low window.
const EDGE: f32 = 118.0;
const LOW: f32 = 64.0;
/// How far past them the pointer is still on them, and across an arrow, which comes after that.
const PAST: f32 = 6.0;
const ARROW: f32 = 20.0;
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
    /// The first one that has a bar: none goes away while the conversation is on screen.
    first: Option<MessageId>,
    /// The top of the bars, which nothing moves under the pointer or the keyboard.
    held: Option<f32>,
}

/// What is on screen of the conversation.
pub struct Seen<'a> {
    /// The items in view, with how far under its top theirs is.
    pub items: &'a [(usize, f32)],
    /// The item that a person is at.
    pub read: usize,
    pub is_end: bool,
    /// The message that is on its way there.
    pub goal: Option<MessageId>,
    /// Whether the conversation begins with work from another one, and whether it is one of a mochi.
    pub given: bool,
    pub mochi: bool,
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
fn said(open: &Conversation, message: &Message) -> String {
    let text = message
        .parts
        .iter()
        .filter_map(|part| if let Part::Text(text) = part { Some(crate::web::points::shown(text)) } else { None });
    let text = text.map(|text| answers(open, text).map_or(text, |(_, said)| said));
    text.flat_map(str::split_whitespace).take(60).collect::<Vec<_>>().join(" ")
}

/// The last that was said for the prompt of this item, on one line.
fn answer(messages: &[Message], prompt: usize, mochi: bool) -> Option<String> {
    let after = messages.get(prompt + 1..)?;
    let end = after.iter().position(|message| message.head.role == Role::User).unwrap_or(after.len());
    after[..end].iter().rev().flat_map(|message| message.parts.iter().rev()).find_map(|part| {
        let Part::Text(text) = part else { return None };
        let said = if mochi { chats::preview(&unmarked(&text.text)) } else { chats::preview(&text.text) };
        Some(said).filter(|said| !said.is_empty())
    })
}

/// The places of the prompts, from the first to the last. They share the bars where these would touch.
struct Bars {
    top: f32,
    tall: f32,
    count: usize,
}

impl Bars {
    /// There are two of them at least. They are in the middle, or begin where they were `held` and come closer.
    fn new(view: Rect, count: usize, held: Option<f32>) -> Self {
        let room = (view.height() - EDGE * 2.0).max(LOW);
        let tall = (count - 1) as f32 * STEP;
        let (first, last) = (view.center().y - room / 2.0, view.center().y + room / 2.0);
        let top = held.map(|top| top.min(last - tall.min(LOW)).max(first));
        let tall = tall.min(top.map_or(room, |top| last - top));
        Self { top: top.unwrap_or(view.center().y - tall / 2.0), tall, count }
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

/// The prompts that are known here, by their items.
struct Known<'a> {
    items: Vec<usize>,
    /// How many there are before them.
    before: usize,
    seen: &'a Seen<'a>,
}

impl Known<'_> {
    /// The one that is read.
    fn read(&self) -> Option<usize> {
        let read = self.items.iter().rposition(|item| *item <= self.seen.read).map(|read| self.before + read);
        read.or(self.before.checked_sub(1))
    }

    /// Those with something of theirs in view.
    fn shown(&self) -> Range<usize> {
        let [Some((first, _)), Some((last, _))] = [self.seen.items.first(), self.seen.items.last()] else {
            return 0..0;
        };
        let begin = self.items.partition_point(|item| item <= first).saturating_sub(1);
        self.before + begin..self.before + self.items.partition_point(|item| item <= last)
    }

    /// The last one that begins over what is in view.
    fn over(&self) -> Option<usize> {
        let is_over = |item: &usize| self.seen.items.first().is_none_or(|(first, top)| (item, *top) < (first, -1.0));
        (self.before + self.items.partition_point(is_over)).checked_sub(1)
    }

    /// The first one under what is read.
    fn under(&self) -> Option<usize> {
        let is_under = |item: &usize| match self.seen.items.iter().find(|(seen, _)| seen == item) {
            Some((_, top)) => *top > FRAME_GAP + 1.0,
            None => self.seen.items.last().is_some_and(|(last, _)| item > last),
        };
        self.items.iter().position(is_under).filter(|_| !self.seen.is_end).map(|under| self.before + under)
    }
}

impl Rail {
    /// Draws it. Returns the message to go to.
    pub fn show(
        &mut self,
        ui: &Ui,
        set: &Setter,
        view: Rect,
        open: &Conversation,
        seen: &Seen<'_>,
    ) -> Option<MessageId> {
        // Those that are not known here come a moment later: a few bars that become ten would jump.
        if open.before.is_some() && open.prompts.is_none() {
            return None;
        }
        let is_given = |item: usize| seen.given && item == 0 && open.before.is_none();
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
        if count < 2 || view.height() < LOW + (PAST + ARROW) * 2.0 {
            return None;
        }
        let known = Known { items: here.iter().map(|(item, _)| *item).collect(), before: count - here.len(), seen };
        let place = |id: MessageId| self.all.iter().position(|(known, _)| *known == id);
        let goes = seen.goal.and_then(place);
        let read = goes.or(known.read()).unwrap_or_default();
        let held = self.held.take();
        let first = self.first.and_then(place).unwrap_or(count);
        let first = if held.is_some() { first } else { first.min(known.before).min(read) };
        let first = first.min(goes.unwrap_or(first)).min(count.saturating_sub(FEW));
        self.first = Some(self.all[first].0);
        let bars = Bars::new(view, count - first, held);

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
        let pointed = pointer.map(|at| first + bars.at(at.y));
        self.keyed = strip.has_focus().then(|| step(ui, id, self.keyed.unwrap_or(read), first..count));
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
        let bar_of = |prompt: usize| prompt.checked_sub(first).map(|prompt| bars.bar(prompt));
        self.peak = follow(ui, self.peak.filter(|_| lens > 0.0), aimed.and_then(bar_of));
        let shown = known.shown();
        let lit = shown.end.checked_sub(1).and_then(bar_of).zip(bar_of(shown.start.max(first)));
        for bar in 0..bars.bars() {
            let far = self.peak.map_or(f32::INFINITY, |peak| (bar as f32 - peak) / WAVE);
            let is = |prompt| bar_of(prompt) == Some(bar);
            let from = pos2(view.left() + 10.0, bars.place(bar, bars.bars()));
            let how = (is(read), aimed.is_some_and(is), lit.is_some_and(|(to, from)| (from..=to).contains(&bar)));
            line(ui, set.theme, from, (-far * far / 2.0).exp() * lens, how);
        }
        let near = ui.rect_contains_pointer(ground.expand2(vec2(0.0, ARROW)));
        let ways = goes.map(|goes| (goes.checked_sub(1), Some(goes + 1).filter(|next| *next < count)));
        let (over, under) = ways.unwrap_or_else(|| (known.over(), known.under()));
        let over = over.filter(|_| arrow(ui, set, (id, near), pos2(ground.left(), ground.top() - ARROW), true));
        let under = under.filter(|_| arrow(ui, set, (id, near), ground.left_bottom(), false));
        if let Some(aimed) = aimed {
            let at = pos2(ground.right() + 8.0, bars.place(aimed - first, count - first));
            if strip.has_focus() {
                ring(
                    ui,
                    Rect::from_min_max(pos2(ground.left(), at.y - 5.0), pos2(ground.right(), at.y + 5.0)),
                    set.theme,
                );
            }
            let item = aimed.checked_sub(known.before).map(|here| known.items[here]);
            let answer = item.and_then(|item| answer(&open.messages, item, seen.mochi));
            preview(ui, set, at, view, said(aimed), answer);
        }
        if pointed.is_some() {
            ui.set_cursor_icon(CursorIcon::PointingHand);
        }
        let is_keyed = |id| ui.memory(|memory| memory.has_focus(id));
        let holds = near || is_on || [id, id.with(true), id.with(false)].into_iter().any(is_keyed);
        self.held = holds.then_some(bars.top);
        let to = if strip.clicked_by(PointerButton::Primary) || strip.drag_stopped_by(PointerButton::Primary) {
            pointed
        } else {
            strip.clicked().then_some(named)
        };
        if to.is_some() {
            strip.surrender_focus();
        }
        let to = to.or(over).or(under)?;
        // It gets its mark at once, also when it is known here and nothing has to come for it.
        self.first = Some(self.all[first.min(to)].0);
        Some(self.all[to].0)
    }
}

/// The arrow over the bars or under them, which shows as the pointer is `near`, or always for a finger, which is near
/// nothing before it presses. Says whether it was pressed.
fn arrow(ui: &Ui, set: &Setter, (id, near): (Id, bool), at: Pos2, up: bool) -> bool {
    let name = set.words.say(if up { PREVIOUS } else { NEXT });
    let (id, place) = (id.with(up), Rect::from_min_size(at, Vec2::splat(ARROW)));
    let pressed = press(ui, id, place, name, Look::Bare, set.theme).on_hover_text(name);
    let shows = ui.ctx().animate_bool_with_time(id, near || pressed.has_focus(), takes(ui.ctx(), 0.15));
    let shows = if ui.input(|input| input.has_touch_screen()) { shows.max(0.5) } else { shows };
    if shows > 0.0 {
        let ink = sheet::ink(ui, &pressed, set.theme).gamma_multiply(shows);
        let mark = set.icon(if up { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, ink);
        ui.painter().galley(place.center() - mark.size() / 2.0, mark, ink);
    }
    pressed.clicked()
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
fn step(ui: &Ui, id: Id, prompt: usize, all: Range<usize>) -> usize {
    let vertical_arrows = true;
    let filter = EventFilter { vertical_arrows, ..<_>::default() };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
    ui.input(|input| {
        // With one of those they go to another conversation.
        if input.modifiers.any() {
            return prompt;
        }
        let (up, down) = (input.num_presses(Key::ArrowUp), input.num_presses(Key::ArrowDown));
        let from = if input.key_pressed(Key::Home) { all.start } else { prompt };
        let from = if input.key_pressed(Key::End) { all.end } else { from };
        (from + down).saturating_sub(up).clamp(all.start, all.end - 1)
    })
}

/// All the prompts: those that the core named and that are not known here, then those that are.
fn all(open: &Conversation, here: &[(usize, &Message)]) -> Vec<(MessageId, String)> {
    // Once all is known here, what the core named may be gone since.
    let named = open.prompts.as_deref().filter(|_| open.before.is_some()).unwrap_or_default();
    let is_here = |id: MessageId| here.iter().any(|(_, message)| message.head.id == id);
    let before = named.iter().take_while(|prompt| !is_here(prompt.id));
    let before = before.map(|prompt| (prompt.id, prompt.text.clone()));
    before.chain(here.iter().map(|(_, message)| (message.head.id, said(open, message)))).collect()
}

/// `near` goes from 0 to 1 as the pointer comes. The prompt that is read is longer, and those in view are brighter.
fn line(ui: &Ui, theme: &Theme, from: Pos2, near: f32, (read, aimed, shown): (bool, bool, bool)) {
    let wide = if read { 14.0 + 8.0 * near } else { 8.0 + 14.0 * near };
    let ink = match (read, aimed) {
        (true, _) => theme.accent,
        (false, true) => theme.foreground,
        (false, false) if shown => theme.foreground.gamma_multiply(0.6),
        (false, false) => theme.muted.gamma_multiply(0.35 + 0.65 * near),
    };
    ui.painter().rect_filled(Rect::from_min_size(from - vec2(0.0, 1.0), vec2(wide, 2.0)), 1, ink);
}

/// What the person said and what was answered, beside the bar and within the view.
fn preview(ui: &Ui, set: &Setter, at: Pos2, view: Rect, said: &str, answer: Option<String>) {
    const ROOM: f32 = 296.0;
    let theme = set.theme;
    let lines = |text: String, face: Face, ink: Color32, max_rows: usize| {
        let mut job = egui::text::LayoutJob::single_section(text, Theme::text(face, TEXT_BODY, ink));
        job.wrap = TextWrapping { max_width: ROOM, max_rows, ..TextWrapping::default() };
        set.job(job)
    };
    // One line is enough to know a prompt by what came of it.
    let said = lines(said.into(), Face::Medium, theme.foreground, if answer.is_some() { 1 } else { 3 });
    let answer = answer.map(|answer| lines(answer, Face::Text, theme.muted, 3));
    let under = said.size().y + 4.0;
    let tall = answer.as_ref().map_or(said.size().y, |answer| under + answer.size().y);
    let wide = answer.as_ref().map_or(said.size().x, |_| ROOM);
    let size = vec2(wide, tall) + vec2(24.0, 20.0);
    let top = (at.y - size.y / 2.0).min(view.bottom() - 8.0 - size.y).max(view.top() + 8.0);
    let place = Rect::from_min_size(pos2(at.x, top), size);
    let painter = ui.ctx().layer_painter(LayerId::new(Layer::Tooltip, Id::unique("said")));
    painter.add(theme.shadow().as_shape(place, RADIUS_LG));
    painter.rect(place, RADIUS_LG, theme.overlay(), Theme::hairline(theme.edge), StrokeKind::Inside);
    painter.galley(place.min + vec2(12.0, 10.0), said, Color32::PLACEHOLDER);
    if let Some(answer) = answer {
        painter.galley(place.min + vec2(12.0, 10.0 + under), answer, Color32::PLACEHOLDER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::ThreadId;

    const COUNTS: [usize; 8] = [2, 20, 41, 42, 60, 150, 300, 1000];

    fn bars(count: usize) -> Bars {
        Bars::new(Rect::from_min_max(pos2(0.0, 40.0), pos2(1000.0, 660.0)), count, None)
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
    /// Under the pointer they grow from where they are down to where the view ends, and move only when it has no room.
    #[test]
    fn what_is_held_does_not_move() {
        let of = |view: f32, count: usize, held: Option<f32>| {
            let bars = Bars::new(Rect::from_min_max(pos2(0.0, 40.0), pos2(1000.0, view)), count, held);
            (bars.top, bars.top + bars.tall)
        };
        assert_eq!(of(660.0, 20, None), (274.0, 426.0));
        assert_eq!(of(660.0, 28, Some(274.0)), (274.0, 490.0));
        assert_eq!(of(660.0, 90, Some(274.0)), (274.0, 660.0 - EDGE));
        assert_eq!(of(660.0, 90, None), (40.0 + EDGE, 660.0 - EDGE));
        assert_eq!(of(400.0, 90, Some(274.0)), (282.0 - LOW, 282.0));
        assert_eq!(of(400.0, 2, Some(300.0)), (282.0 - STEP, 282.0));
        assert_eq!(of(200.0, 90, Some(274.0)), (120.0 - LOW / 2.0, 120.0 + LOW / 2.0));
    }

    /// Two prompts that are not known here, then four at these items.
    #[test]
    fn the_arrows_lead_out_of_what_is_in_view() {
        let ways = |items: &[(usize, f32)], read: usize, is_end: bool| {
            let seen = Seen { items, read, is_end, goal: None, given: false, mochi: false };
            let known = Known { items: vec![1, 4, 7, 10], before: 2, seen: &seen };
            (known.read(), known.shown(), known.over(), known.under())
        };
        // In the answer to the second: up to where it was asked, and down to the third, which is in view already.
        assert_eq!(ways(&[(4, -90.0), (5, 20.0), (7, 300.0)], 5, false), (Some(3), 3..5, Some(3), Some(4)));
        // At the second itself.
        assert_eq!(ways(&[(3, -50.0), (4, FRAME_GAP), (5, 60.0)], 4, false), (Some(3), 2..4, Some(2), Some(4)));
        // Over the first of them is one that is not known here.
        assert_eq!(ways(&[(0, -10.0), (1, 40.0)], 0, false), (Some(1), 2..3, Some(1), Some(2)));
        // At the end, with the last two in view.
        assert_eq!(ways(&[(6, -5.0), (7, 40.0), (11, 200.0)], 12, true), (Some(5), 3..6, Some(3), None));
    }

    #[test]
    fn a_prompt_says_what_came_of_it() {
        let message = |role: &str, parts: &[&str]| {
            let parts: Vec<_> = parts.iter().map(|text| serde_json::json!({ "type": "text", "text": text })).collect();
            let [id, turn] = [MessageId::new().to_string(), TurnId::new().to_string()];
            let message = serde_json::json!({
                "id": id, "threadId": ThreadId::new().to_string(), "turnId": turn, "role": role, "state": "complete",
                "createdAt": 0, "parts": parts,
            });
            Message::from(serde_json::from_value::<api::messages::Message>(message).unwrap())
        };
        let messages = [
            message("user", &["Bake it"]),
            message("assistant", &["I look at the oven"]),
            message("assistant", &["## Done\n\nThe **bread** is ready", "  "]),
            message("user", &["Slice it"]),
        ];
        assert_eq!(answer(&messages, 0, false).as_deref(), Some("Done The bread is ready"));
        assert_eq!(answer(&messages, 3, false), None);
    }
}
