//! The keyboard of a phone, and the field it writes in.
//!
//! A keyboard of Android corrects the words around the caret, so it needs the whole text and not only the letters that
//! come. `Keys.java` holds a copy of it: the keyboard writes there, and here each change of the copy becomes what egui
//! hears from the input method of a desktop. What the window changes by itself goes the other way. Each text that is
//! given has a number, and what the keyboard did to an older one is left.

use super::{
    change::{Copy, changes, press, put},
    copies, java, page,
};
use crate::{app::late, composer};
use egui::{
    Context, Event, IMEPurpose, Id, ImeEvent, Key, Modifiers, OutputCommand, PlatformOutput, RawInput, Role,
    output::{IMEOutput, OutputEvent},
    text_edit::TextEditState,
};
use std::{cell::RefCell, collections::VecDeque, ops::Range, sync::Mutex};

/// What a field is, as `Keys.java` says it.
const NONE: i32 = 0;
const LINE: i32 = 1;
const LINES: i32 = 2;
const SECRET: i32 = 3;
/// A shell, which has no text: what is written goes to its program at once.
const SHELL: i32 = 4;

/// The keys that are of use to a window and that a keyboard on the screen may have, by the numbers of Android.
const KEYS: [(i32, Key); 13] = [
    (19, Key::ArrowUp),
    (20, Key::ArrowDown),
    (21, Key::ArrowLeft),
    (22, Key::ArrowRight),
    (61, Key::Tab),
    (66, Key::Enter),
    (67, Key::Backspace),
    (92, Key::PageUp),
    (93, Key::PageDown),
    (111, Key::Escape),
    (112, Key::Delete),
    (122, Key::Home),
    (123, Key::End),
];

#[derive(Debug)]
pub enum Came {
    /// All of the text, what is selected of it, the word that the keyboard is at, and the number of what it was given.
    Written {
        text: Vec<char>,
        held: (usize, usize),
        word: Option<Range<usize>>,
        serial: i32,
    },
    Pressed(i32, i32),
    /// In a shell.
    Typed(String, i32),
    Pasted(String, i32),
}

static CAME: Mutex<VecDeque<Came>> = Mutex::new(VecDeque::new());

/// Hears it, on the thread of Java.
pub fn came(one: Came) {
    if let Ok(mut all) = CAME.lock() {
        // The last text holds all that the ones before it changed.
        if matches!((all.back(), &one), (Some(Came::Written { .. }), Came::Written { .. })) {
            all.pop_back();
        }
        all.push_back(one);
    }
    page::wakes();
}

struct Field {
    id: Id,
    kind: i32,
    copy: Copy,
    /// Something was pasted since over a secret, of which egui says nothing but how long it is.
    stale: bool,
}

#[derive(Default)]
struct Keys {
    field: Option<Field>,
    serial: i32,
    /// The number of the first text that this field was given: a key of an older one was for another field.
    since: i32,
    /// The number of the last text that the keyboard has, and the keys that it pressed before that: a letter that came
    /// with one of them is in what it says of that text.
    has: i32,
    early: Vec<Came>,
    /// The box of a message in this frame, and whether something is offered over it.
    laid: Option<(String, bool)>,
    offers: bool,
    /// The fields of this frame that take more than one line, however few they have.
    lines: Vec<Id>,
    /// What the field that has the keyboard held last.
    known: Option<(Id, String)>,
    focused: Option<Id>,
    /// Where the caret goes once the letters are in.
    goes: Option<(usize, usize)>,
    typed: bool,
    /// Whether the field was pressed since the keyboard was last there. A press that came and went between two frames
    /// finds a field that has no caret yet, and asks for no keyboard before the next one.
    pressed: u8,
}

thread_local!(static ALL: RefCell<Keys> = RefCell::default());

/// Whether all of it was given to the window.
pub fn is_heard() -> bool {
    CAME.lock().is_ok_and(|all| all.is_empty())
}

/// The text of the box of a message, before the keys of this frame.
pub fn hears(text: &str, offers: bool) {
    ALL.with_borrow_mut(|keys| keys.laid = Some((text.into(), offers)));
}

/// The text of a field of several lines, which something else than its keys may have changed.
pub fn says(id: Id, text: &str) {
    ALL.with_borrow_mut(|keys| {
        keys.lines.push(id);
        if let Some((_, known)) = keys.known.as_mut().filter(|(of, known)| *of == id && known != text) {
            *known = text.into();
        }
    });
}

/// Has the window hear what the keyboard did since the last frame, given what the box of a message has now: it is empty
/// once that was sent, whatever the keyboard still has. What was pasted by hand comes first.
pub fn gives(ctx: &Context, input: &mut RawInput, own: &str, pasted: Option<Event>) {
    ALL.with_borrow_mut(|keys| {
        let mut had = pasted.is_some();
        if let Some(field) = &mut keys.field
            && had
            && field.copy.word.take().is_some()
        {
            // egui selects the word that is being written, and would paste in its place.
            put(ctx, field.id, field.copy.held);
        }
        if had {
            keys.pastes();
        }
        input.events.extend(pasted);
        let Ok(mut all) = CAME.lock() else { return };
        while let Some(one) = all.pop_front() {
            if let Came::Pressed(_, serial) | Came::Typed(_, serial) | Came::Pasted(_, serial) = &one {
                if serial.wrapping_sub(keys.since) < 0 {
                    continue;
                }
                let is_shell = keys.field.as_ref().is_some_and(|field| field.kind == SHELL);
                if *serial != keys.serial && keys.has != keys.serial && !is_shell {
                    keys.early.push(one);
                    continue;
                }
                if had && keys.goes.is_some() {
                    // It is done where the keyboard left the caret, which goes there after a frame.
                    all.push_front(one);
                    ctx.request_repaint();
                    return;
                }
                keys.goes = None;
            }
            match one {
                Came::Written { serial, .. } if serial != keys.serial => continue,
                // Where it goes is said before a frame, once.
                Came::Written { .. } if had => {
                    all.push_front(one);
                    ctx.request_repaint();
                    return;
                }
                Came::Written { text, held, word, .. } => {
                    let Some(field) = &mut keys.field else { continue };
                    let mut now = Copy { text, held, word };
                    let is_box = field.id == composer::field();
                    let had: String = field.copy.text.iter().collect();
                    let (at, events) = if is_box && had != own {
                        let written: String = now.text.iter().collect();
                        let text: Vec<char> = composer::both(&had, own, &written).chars().collect();
                        let end = |text: &[char]| (text.len(), text.len());
                        let was = Copy { held: end(&[]), text: own.chars().collect(), word: None };
                        let then = Copy { held: end(&text), text, word: None };
                        // The keyboard is given all of it after this frame.
                        now.word = None;
                        keys.goes = None;
                        changes(&was, &then, keys.offers)
                    } else {
                        let changes = changes(&field.copy, &now, keys.offers && is_box);
                        if !matches!(changes.1.last(), Some(Event::Ime(ImeEvent::Preedit { .. }))) {
                            now.word = None;
                        }
                        let is_new = (&now.text, now.held) != (&field.copy.text, field.copy.held);
                        keys.goes = (is_new && now.word.is_none()).then_some(now.held);
                        changes
                    };
                    if let Some(at) = at {
                        put(ctx, field.id, at);
                    }
                    input.events.extend(events);
                    field.copy = now;
                    keys.has = keys.serial;
                    keys.early.drain(..).rev().for_each(|early| all.push_front(early));
                }
                Came::Pressed(code, _) => {
                    if let Some((_, key)) = KEYS.iter().find(|(known, _)| *known == code) {
                        press(&mut input.events, *key, Modifiers::NONE);
                    }
                }
                Came::Typed(text, _) => {
                    if keys.field.as_ref().is_none_or(|field| field.kind != SHELL) {
                        continue;
                    }
                    for (nth, line) in text.split('\n').enumerate() {
                        if nth > 0 {
                            press(&mut input.events, Key::Enter, Modifiers::NONE);
                        }
                        if !line.is_empty() {
                            input.events.push(Event::Text(line.into()));
                        }
                    }
                }
                Came::Pasted(text, _) => {
                    keys.pastes();
                    input.events.push(Event::Paste(text));
                }
            }
            had = true;
        }
    });
}

fn halves(text: &[char], letters: usize) -> i32 {
    text.iter().take(letters).map(|letter| letter.len_utf16() as i32).sum()
}

impl Keys {
    /// What is known of a secret is worth nothing once something is pasted there, were the new one as long.
    fn pastes(&mut self) {
        self.field.iter_mut().for_each(|field| field.stale = field.kind == SECRET);
    }

    /// Has the keyboard write in this field, or in none.
    fn opens(&mut self, field: Option<Field>) {
        self.serial = self.serial.wrapping_add(1);
        (self.goes, self.pressed) = (None, 0);
        let had = self.field.as_ref().zip(field.as_ref()).filter(|(had, now)| had.id == now.id && had.kind == now.kind);
        if had.is_none() {
            (self.since, self.has) = (self.serial, self.serial);
            self.early.clear();
        }
        match &field {
            Some(Field { kind, copy: Copy { text, held, .. }, .. }) => {
                let held = (halves(text, held.0), halves(text, held.1));
                // What was written since is not lost: Java knows it from this one.
                let had = had.map(|(had, _)| had.copy.text.iter().collect::<String>());
                java::field(*kind, (&text.iter().collect::<String>(), had.as_deref()), held, self.serial);
            }
            None => java::field(NONE, ("", None), (0, 0), self.serial),
        }
        self.field = field;
    }

    fn rest(&mut self, ctx: &Context, asked: Option<IMEOutput>, said: Option<String>) {
        let (laid, lines) = (self.laid.take(), std::mem::take(&mut self.lines));
        self.offers = laid.as_ref().is_some_and(|(_, offers)| *offers);
        let had = std::mem::replace(&mut self.focused, ctx.memory(egui::Memory::focused));
        // The person put the keyboard away, which leaves the field as it is until it is pressed again.
        let typed = page::typed();
        let shut = std::mem::replace(&mut self.typed, typed) && !typed;
        self.pressed = if had == self.focused { self.pressed.saturating_sub(1) } else { 0 };
        let is_shell = asked.as_ref().is_some_and(|asked| asked.purpose == IMEPurpose::Terminal);
        let is_there =
            |id: &Id| late::drawn(ctx, *id).is_some() && (is_shell || TextEditState::load(ctx, *id).is_some());
        let Some(id) = self.focused.filter(is_there) else {
            if self.field.is_some() {
                self.opens(None);
            }
            return;
        };
        let is_open = self.field.as_ref().is_some_and(|field| field.id == id);
        if shut && is_open {
            let is_last = |one: &Came| matches!(one, Came::Written { serial, .. } if *serial == self.serial);
            if CAME.lock().is_ok_and(|all| all.iter().any(is_last)) {
                // What it wrote as it went is read first.
                self.typed = true;
                ctx.request_repaint();
                return;
            }
            return self.opens(None);
        }
        let is_box = id == composer::field();
        let laid = laid.filter(|_| is_box).map(|(text, _)| text);
        let known = self.known.take().filter(|(of, _)| *of == id).map(|(_, text)| text);
        let Some(text) = is_shell.then(String::new).or(said).or(laid).or(known) else {
            // What is written next is not for the field before it.
            if !is_open && self.field.is_some() {
                self.opens(None);
            }
            return;
        };
        self.known = Some((id, text.clone()));
        if !is_open {
            // That of a message has the keys of a computer at any time: here only a press opens the keyboard.
            if ctx.read_response(id).is_some_and(|field| field.clicked()) {
                self.pressed = 3;
            }
            if self.pressed > 0 && asked.is_none() {
                ctx.request_repaint();
            }
            if asked.is_none() || self.pressed == 0 && (is_box || had == Some(id)) {
                if self.field.is_some() {
                    self.opens(None);
                }
                return;
            }
        }
        let kind = match (&asked, &self.field) {
            (Some(asked), _) if asked.purpose == IMEPurpose::Password => SECRET,
            _ if is_shell => SHELL,
            _ if is_box || lines.contains(&id) => LINES,
            // One that grows is the same one, or the keyboard would begin again within a word.
            (asked, Some(field)) if is_open && (asked.is_none() || matches!(field.kind, LINE | LINES)) => field.kind,
            (Some(asked), _) if asked.rect.height() > asked.cursor_rect.height() * 1.9 => LINES,
            _ => LINE,
        };
        let held = TextEditState::load(ctx, id).and_then(|state| state.cursor.char_range());
        let held = held.map_or((0, 0), |range| {
            let [from, to] = [range.primary.index.0, range.secondary.index.0];
            (from.min(to), from.max(to))
        });
        self.agrees(ctx, (id, kind), (text.chars().collect(), held));
    }

    /// Has the keyboard know of the text as it is, unless it knows already.
    fn agrees(&mut self, ctx: &Context, (id, kind): (Id, i32), (mut text, mut held): (Vec<char>, (usize, usize))) {
        let goes = self.goes.take();
        let mut was_word = false;
        if let Some(Field { copy, stale, .. }) =
            self.field.as_ref().filter(|field| field.id == id && field.kind == kind)
        {
            // What is secret is said as so many points.
            let same = if kind == SECRET { !stale && copy.text.len() == text.len() } else { copy.text == text };
            let touched = ctx.input(|input| input.pointer.any_down() || input.pointer.any_released());
            if same && let Some(goes) = goes.filter(|goes| *goes != held && !touched) {
                put(ctx, id, goes);
                ctx.request_repaint();
                return;
            }
            let expects = copy.word.as_ref().map_or(copy.held, |word| (word.start, word.end));
            if same && held == expects {
                return;
            }
            was_word = copy.word.is_some();
            if same {
                // The keyboard goes on with the letters of a secret, and not with its points.
                text.clone_from(&copy.text);
            }
        }
        if was_word && held.0 != held.1 {
            // egui selects the word that is being written, which the keyboard goes on after.
            held.0 = held.1;
            put(ctx, id, held);
        }
        self.opens(Some(Field { id, kind, copy: Copy { text, held, word: None }, stale: false }));
    }
}

/// Has the system do what the window asked of it, once all of a frame is there.
pub fn asks(output: &mut PlatformOutput) {
    output.commands.retain(|ask| {
        match ask {
            OutputCommand::CopyText(text) => copies(text),
            OutputCommand::OpenUrl(to) => java::follow(&to.url),
            _ => return true,
        }
        false
    });
}

/// Ends a frame: the keyboard hears what the window left in the field.
pub fn rest(ctx: &Context) {
    let (asked, said) = ctx.output_mut(|output| {
        // Only a field that was pressed or that changed is there. The one before may be, if its last letter came with
        // the press on this one.
        let said = output.events.iter().filter(|event| event.widget_info().role == Role::TextInput);
        let is_pressed = |event: &OutputEvent| {
            use OutputEvent::{Clicked, DoubleClicked, FocusGained, TripleClicked};
            matches!(event, Clicked(_) | DoubleClicked(_) | TripleClicked(_) | FocusGained(_))
        };
        let said = said.max_by_key(|event| is_pressed(event));
        let said = said.and_then(|event| event.widget_info().current_text_value.clone());
        // The keyboard is opened here, and not by winit.
        (output.ime.take(), said)
    });
    ALL.with_borrow_mut(|keys| keys.rest(ctx, asked, said));
}
