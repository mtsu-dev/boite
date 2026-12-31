//! The box that a page is written in: that of the browser, over the one which is drawn. A phone gives its own keyboard
//! nothing less: the corrections, the accents, what is dictated, and the menu that pastes.

pub use crate::browser::page::back;
pub use crate::browser::{is_touched, taps, typed as is_typed};
use crate::{
    app::{Seat, Shown},
    composer::{both, caret, field, put_caret},
    theme::{LEADING_READING, TEXT_READING},
};
use egui::{Color32, Context, Event, Id, Key, Modifiers, Popup, Rect, Ui, text::LayoutJob};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Element, HtmlTextAreaElement, KeyboardEvent};

/// The keys that what is offered over the box has while it is there.
const OFFERED: [(&str, Key); 5] = [
    ("ArrowUp", Key::ArrowUp),
    ("ArrowDown", Key::ArrowDown),
    ("Tab", Key::Tab),
    ("Escape", Key::Escape),
    ("Enter", Key::Enter),
];

/// The browser measures its words a little wider than they are drawn. A line that is whole here must not break there.
const SLACK: f32 = 4.0;

#[derive(Default)]
struct Heard {
    /// Enter was pressed to send.
    entered: Cell<bool>,
    /// Something is offered over the box.
    offers: Cell<bool>,
    keys: RefCell<Vec<Event>>,
}

/// Which box is written in: one area is for all of them.
pub type Of = (Seat, Shown);

/// What was written in a box that is no more the one in view: what it had, and what it has now.
pub struct Left {
    pub of: Of,
    pub had: String,
    pub written: String,
}

struct Laid {
    area: HtmlTextAreaElement,
    /// The same words under it, when some of them have an ink of their own: the box has one for all.
    marked: Element,
    marks: String,
    under: String,
    of: Of,
    heard: Rc<Heard>,
    /// What both sides have.
    text: String,
    /// The frame that it was laid in.
    laid: u64,
    style: String,
}

thread_local! {
    static BOX: RefCell<Option<Laid>> = const { RefCell::new(None) };
    static LEFT: RefCell<Option<Left>> = const { RefCell::new(None) };
}

impl Laid {
    fn new(ctx: &Context, of: Of) -> Option<Self> {
        let document = web_sys::window()?.document()?;
        let area: HtmlTextAreaElement = document.create_element("textarea").ok()?.dyn_into().ok()?;
        area.set_id("written");
        area.set_attribute("autocapitalize", "sentences").ok()?;
        area.set_attribute("autocomplete", "off").ok()?;
        area.set_attribute("enterkeyhint", if is_touched() { "enter" } else { "send" }).ok()?;
        let heard = Rc::new(Heard::default());

        let wakes = ctx.clone();
        let hears = Closure::<dyn FnMut()>::new(move || wakes.request_repaint());
        for event in ["input", "focus", "blur", "select", "keyup", "pointerup"] {
            area.add_event_listener_with_callback(event, hears.as_ref().unchecked_ref()).ok()?;
        }
        // It lives as long as the page does.
        hears.forget();
        let marked = document.create_element("div").ok()?;
        marked.set_id("marked");
        marked.set_attribute("aria-hidden", "true").ok()?;
        let (from, to) = (area.clone(), marked.clone());
        let goes = Closure::<dyn FnMut()>::new(move || to.set_scroll_top(from.scroll_top()));
        area.add_event_listener_with_callback("scroll", goes.as_ref().unchecked_ref()).ok()?;
        goes.forget();
        let (keys, wakes) = (heard.clone(), ctx.clone());
        let pressed = Closure::<dyn FnMut(_)>::new(move |event: KeyboardEvent| {
            if keys.press(&event) {
                event.prevent_default();
                wakes.request_repaint();
            }
        });
        area.add_event_listener_with_callback("keydown", pressed.as_ref().unchecked_ref()).ok()?;
        pressed.forget();
        document.body()?.append_child(&marked).ok()?;
        document.body()?.append_child(&area).ok()?;
        let (marks, under, text, style) = Default::default();
        Some(Self { area, marked, marks, under, of, heard, text, laid: 0, style })
    }

    /// What was written since it was laid last.
    fn left(&mut self) -> Option<Left> {
        let written = self.area.value();
        (written != self.text).then(|| {
            let had = std::mem::replace(&mut self.text, written.clone());
            Left { of: self.of, had, written }
        })
    }

    /// Keeps it for its box.
    fn leave(&mut self, ctx: &Context) {
        if let Some(left) = self.left() {
            LEFT.set(Some(left));
            ctx.request_repaint();
        }
        // It was pressed for what is no more there.
        self.heard.entered.set(false);
    }

    fn style(&mut self, style: String) {
        if self.style != style {
            let _ = self.area.set_attribute("style", &style);
            self.style = style;
        }
    }

    /// The words of the box in their inks, where that is. None of them shows the box as it is.
    fn mark(&mut self, marks: String, place: &str) {
        let under = if marks.is_empty() { "display:none" } else { place };
        if self.under != under {
            let _ = self.marked.set_attribute("style", under);
            self.under = under.into();
        }
        if self.marks != marks {
            self.marked.set_inner_html(&marks);
            self.marks = marks;
        }
        self.marked.set_scroll_top(self.area.scroll_top());
    }
}

impl Heard {
    /// Whether the window has this key, and not the box.
    fn press(&self, event: &KeyboardEvent) -> bool {
        // An input method is choosing letters.
        if event.is_composing() || event.key_code() == 229 {
            return false;
        }
        let modifiers = Modifiers {
            alt: event.alt_key(),
            ctrl: event.ctrl_key(),
            shift: event.shift_key(),
            mac_cmd: false,
            command: event.ctrl_key() || event.meta_key(),
        };
        let name = event.key();
        let offered = OFFERED.iter().find(|(known, _)| *known == name).map(|(_, key)| *key);
        if name == "Enter" && !self.offers.get() {
            // The keyboard of a phone has no other way to begin a line.
            let sends = modifiers.command || !modifiers.shift && !is_touched();
            self.entered.set(self.entered.get() || sends);
            return sends;
        }
        // What edits a text stays with it.
        let edits = matches!(name.as_str(), "a" | "c" | "v" | "x" | "z" | "y" | "Z") || name.starts_with("Arrow");
        let key = match offered {
            Some(key) if self.offers.get() || key == Key::Escape => Some(key),
            _ if modifiers.command && !edits => Key::from_name(&name.to_uppercase()),
            _ => None,
        };
        let Some(key) = key else { return false };
        let pressed = Event::Key { key, physical_key: None, pressed: true, repeat: event.repeat(), modifiers };
        self.keys.borrow_mut().push(pressed);
        true
    }
}

fn css(ink: Color32) -> String {
    let [r, g, b, _] = ink.to_array();
    format!("rgb({r} {g} {b})")
}

/// A text as a page has it, with the words that have another ink than `usual`. Nothing when none has.
fn marks(job: &LayoutJob, usual: Color32) -> String {
    if job.sections.iter().all(|section| section.format.color == usual) {
        return String::new();
    }
    let part = |section: &egui::text::LayoutSection| {
        let text = &job.text[section.byte_range.start.0..section.byte_range.end.0];
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        format!("<span style=\"color:{}\">{text}</span>", css(section.format.color))
    };
    // A line that ends the text has no height without something in it.
    job.sections.iter().map(part).chain(["\u{200b}".into()]).collect()
}

/// How many letters are before a place in a text of the browser, which counts in halves of 32 bits.
fn letters(text: &str, halves: u32) -> usize {
    let mut before = 0;
    text.chars().take_while(|letter| (before < halves, before += letter.len_utf16() as u32).0).count()
}

fn halves(text: &str, letters: usize) -> u32 {
    text.chars().take(letters).map(|letter| letter.len_utf16() as u32).sum()
}

/// What was written in a box after it was left, once.
pub fn left() -> Option<Left> {
    LEFT.take()
}

/// The same, with what was written in the one in view since its last picture.
pub fn taken() -> impl Iterator<Item = Left> {
    let now = BOX.with_borrow_mut(|all| all.as_mut()?.left());
    [left(), now].into_iter().flatten()
}

pub fn lay(
    ui: &Ui,
    place: Rect,
    (of, text): (Of, &mut String),
    (ink, offers): (Color32, bool),
    paint: impl FnOnce(&str) -> LayoutJob,
) -> Option<bool> {
    let ctx = ui.ctx();
    BOX.with_borrow_mut(|all| {
        if all.is_none() {
            *all = Laid::new(ctx, of);
        }
        let it = all.as_mut()?;
        it.heard.offers.set(offers);
        if it.of != of {
            it.leave(ctx);
            it.of = of;
        }
        let written = it.area.value();
        if written != it.text {
            // The person wrote, and what they had may have been sent meanwhile.
            *text = both(&it.text, text, &written);
            it.text = written;
        }
        if *text != it.text {
            it.text.clone_from(text);
            it.area.set_value(text);
            let at = halves(text, caret(ctx));
            let _ = it.area.set_selection_range(at, at);
        }
        if let Ok(Some(at)) = it.area.selection_end() {
            let at = letters(&it.text, at);
            if at != caret(ctx) {
                put_caret(ctx, at);
            }
        }
        let is_free = !Popup::is_any_open(ctx) && ctx.memory(|memory| memory.top_modal_layer().is_none());
        let is_seen = is_free && ctx.layer_id_at(place.center()).is_none_or(|layer| layer == ui.layer_id());
        let zoom = ctx.zoom_factor();
        let marks = marks(&paint(text), ink);
        let place = format!(
            "position:fixed;left:calc(var(--left, 0px) + {}px);top:calc(var(--top, 0px) + {}px);width:{}px;height:{}px;font-size:{}px;line-height:{}px;{}",
            place.left() * zoom,
            place.top() * zoom,
            (place.width() + SLACK) * zoom,
            place.height() * zoom,
            TEXT_READING * zoom,
            LEADING_READING * zoom,
            if is_seen { "" } else { "visibility:hidden;" },
        );
        let words = if marks.is_empty() { css(ink) } else { "transparent".into() };
        it.style(format!("{place}color:{words};caret-color:{}", css(ink)));
        it.mark(marks, &place);
        it.laid = ctx.cumulative_frame_nr();
        // A phone opens its keyboard once the box is touched, and not before.
        let mine = ctx.memory(|memory| memory.focused().is_none_or(|focused| focused == field()));
        let known = Id::unique("written over");
        if is_seen && mine && !is_touched() && ctx.data(|data| data.get_temp::<bool>(known)) != Some(true) {
            let _ = it.area.focus();
        }
        ctx.data_mut(|data| data.insert_temp(known, is_seen && mine));
        // One that was pressed while something covers the box sends nothing later.
        let entered = it.heard.entered.take();
        is_seen.then_some(entered)
    })
}

/// Takes the box away unless this frame laid it, and hands on the keys that are not for it.
pub fn rest(ctx: &Context, around: Color32) {
    ground(around);
    BOX.with_borrow_mut(|all| {
        let Some(it) = all else { return };
        if it.laid != ctx.cumulative_frame_nr() {
            it.leave(ctx);
            it.style("display:none".into());
            it.mark(String::new(), "");
        } else if is_touched() && ctx.memory(|memory| memory.focused().is_none_or(|focused| focused == field())) {
            // While a menu hides the box, no other one opens the keyboard for it.
            ctx.output_mut(|output| output.ime = None);
        }
    });
}

thread_local!(static GROUND: RefCell<String> = const { RefCell::new(String::new()) });

/// Gives the page the colour of the window: the browser takes its own bars from it, and the next visit begins with it.
fn ground(around: Color32) {
    let [r, g, b, _] = around.to_array();
    let now = format!("rgb({r} {g} {b})");
    GROUND.with_borrow_mut(|ground| {
        if *ground == now {
            return;
        }
        let document = web_sys::window().and_then(|window| window.document());
        let find = |part| document.as_ref().and_then(|document| document.query_selector(part).ok().flatten());
        if let Some(page) = find("html") {
            let _ = page.set_attribute("style", &format!("background:{now}"));
        }
        if let Some(bars) = find("meta[name=theme-color]") {
            let _ = bars.set_attribute("content", &now);
        }
        if let Some(storage) = crate::browser::storage() {
            let _ = storage.set_item("boite:ground", &now);
        }
        *ground = now;
    });
}

/// The keys that the window has of those pressed in the box.
pub fn keys() -> Vec<Event> {
    BOX.with_borrow(|all| all.as_ref().map(|it| it.heard.keys.take()).unwrap_or_default())
}

/// The text of another field of several lines, which something else than its keys may have changed: only the keyboard of a phone has a copy of it.
pub const fn says(_: Id, _: &str) {}
