//! What a key may do that comes right after what had the keyboard went away. A shell that ended, a file whose tab
//! closed, a page that was left or a card that was answered elsewhere: the person goes on typing for a moment, and the
//! box, or whatever has the keyboard now, would take it for them.
//!
//! Until they pause or press somewhere, such a key only writes: it answers nothing, allows nothing, sends nothing and
//! picks nothing. What was meant for a field that shows dots does not even write, nor does what would act by itself
//! where it lands, in a shell or in a page. When it is the person who sent the keyboard elsewhere, no key is late.

use crate::{composer, panel, terminal};
use egui::{Context, Event, Id, Key, Modifiers, Rect, Ui};
use std::mem;

/// How long no key has to come, in seconds, for the person to have seen where they are.
const QUIET: f64 = 1.0;
/// What a person puts away is there until it has slid out, in seconds, and for this many frames at least.
const LEAVES: f64 = 0.4;
const FRAMES: u8 = 3;

/// What had the keyboard, and was not the box.
#[derive(Clone, Copy)]
struct Had {
    id: Id,
    /// Enter does not leave it: it is a letter there, or sends what is written.
    keeps_enter: bool,
    /// Every key does something there.
    is_raw: bool,
    /// A letter is written there.
    writes: bool,
    /// It shows dots.
    hides: bool,
}

#[derive(Default)]
pub struct Late {
    had: Option<Had>,
    /// The keyboard is elsewhere than in the box, or was until this frame.
    pub elsewhere: bool,
    /// And letters are written there.
    pub writes: bool,
    /// When the person last did what can send the keyboard elsewhere, and how many frames ago.
    did: Option<(f64, u8)>,
    /// When the last of the keys that are late came.
    since: Option<f64>,
    hides: bool,
}

/// Says that the field that has the keyboard shows dots, and whether Enter in it sends what is written.
pub fn hides(ctx: &Context, id: Id, keeps_enter: bool) {
    ctx.data_mut(|data| data.insert_temp(Id::unique("shows dots"), (id, keeps_enter)));
}

/// Says that the keyboard goes where the person expects it, after what they asked for was done.
pub fn expected(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(Id::unique("keyboard expected"), true));
}

/// Where something is, now or in the last frame. To read its response before it is drawn would take the keyboard from it
/// in the frame of a click elsewhere, with the letter that came in it.
pub fn drawn(ctx: &Context, id: Id) -> Option<Rect> {
    ctx.viewport(|now| {
        [&now.this_pass, &now.prev_pass].iter().find_map(|pass| pass.widgets.get(id).map(|one| one.rect))
    })
}

/// Where it was said last that something is there for Escape.
fn closed_by_escape() -> Id {
    Id::unique("closed by escape")
}

/// Says that Escape closes what is drawn here, and does nothing else then.
pub fn closes(ctx: &Context) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(closed_by_escape(), now));
}

/// Whether the pass before this one drew such a thing.
pub fn is_to_close(ctx: &Context) -> bool {
    let last = ctx.data(|data| data.get_temp::<u64>(closed_by_escape()));
    last.is_some_and(|last| last + 1 >= ctx.cumulative_pass_nr())
}

/// Whether this writes, or changes what is written.
const fn writes(key: Key) -> bool {
    matches!(key, Key::Backspace | Key::Delete | Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End)
}

/// A shortcut, unless it is one that sends or takes back.
const fn is_chord(key: Key, held: Modifiers) -> bool {
    (held.command || held.ctrl || held.alt) && !matches!(key, Key::Enter | Key::Z)
}

const fn is_typed(event: &Event) -> bool {
    matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Key { pressed: true, .. })
}

impl Had {
    fn now(ctx: &Context) -> Option<Self> {
        let id = ctx.memory(|memory| memory.focused()).filter(|id| *id != composer::field())?;
        let dots = ctx.data(|data| data.get_temp::<(Id, bool)>(Id::unique("shows dots")));
        let dots = dots.filter(|(of, _)| *of == id);
        let is_raw = terminal::held(ctx).is_some() || panel::is_in_page(ctx);
        let keeps_enter = is_raw || panel::is_in_file(ctx) || dots.is_some_and(|(_, keeps_enter)| keeps_enter);
        let writes = is_raw || ctx.text_edit_focused();
        Some(Self { id, keeps_enter, is_raw, writes, hides: dots.is_some() })
    }

    /// Whether this can send the keyboard elsewhere.
    fn leaves(&self, event: &Event) -> bool {
        match event {
            Event::PointerButton { .. } | Event::Touch { .. } | Event::AccessKitActionRequest(_) => true,
            Event::Key { key, pressed: true, repeat: false, modifiers, .. } => match key {
                Key::Escape | Key::Tab => true,
                Key::Enter => !self.keeps_enter,
                _ if !self.writes || (Key::F1..=Key::F35).contains(key) => true,
                _ => modifiers.command || modifiers.ctrl || modifiers.alt,
            },
            _ => false,
        }
    }
}

impl Late {
    /// Whether what comes now may be meant for something that went away.
    pub const fn is_on(&self) -> bool {
        self.since.is_some()
    }

    /// Follows the keyboard, before anything of the window reads a key.
    pub fn tend(&mut self, ui: &Ui) {
        let (ctx, now) = (ui.ctx(), Had::now(ui.ctx()));
        let had = mem::replace(&mut self.had, now);
        self.elsewhere = had.is_some() || now.is_some();
        self.writes = [had, now].into_iter().flatten().any(|had| had.writes);
        let time = ui.input(|input| input.time);
        self.follow(ui, had, now, time);
        let Some(last) = self.since else { return };
        let presses = |event: &Event| {
            matches!(event, Event::PointerButton { .. } | Event::Touch { .. } | Event::AccessKitActionRequest(_))
        };
        let (pressed, typed) = ui.input(|input| (input.events.iter().any(presses), input.events.iter().any(is_typed)));
        if pressed || !typed && time - last > QUIET {
            (self.since, self.hides) = (None, false);
            return;
        }
        if typed {
            self.since = Some(time);
        }
        let blind = self.hides || now.is_some_and(|now| now.is_raw);
        let stays = |event: &Event| match event {
            Event::Key { key, pressed: true, modifiers, .. } => is_chord(*key, *modifiers) || !blind && writes(*key),
            event => !blind || !is_typed(event),
        };
        ui.input_mut(|input| input.events.retain(stays));
        ctx.request_repaint_after_secs(QUIET as f32);
    }

    /// The keys are late from when the keyboard went elsewhere by itself.
    fn follow(&mut self, ui: &Ui, had: Option<Had>, now: Option<Had>, time: f64) {
        let ctx = ui.ctx();
        let expected = ctx.data_mut(|data| data.remove_temp::<bool>(Id::unique("keyboard expected"))).is_some();
        self.did = self.did.map(|(at, frames)| (at, frames.saturating_add(1)));
        let Some(had) = had else { return };
        if ui.input(|input| input.events.iter().any(|event| had.leaves(event))) {
            self.did = Some((time, 0));
        }
        // What is still there gave the keyboard itself, as a list does whose field has the arrows.
        let is_there = !had.hides && drawn(ctx, had.id).is_some();
        if expected || now.is_some_and(|now| now.id == had.id || is_there) {
            return;
        }
        let asked = self.did.is_some_and(|(at, frames)| frames < FRAMES || !had.hides && time - at < LEAVES);
        if !asked {
            (self.since, self.hides) = (Some(time), self.hides || had.hides);
        }
    }
}
