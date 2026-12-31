//! The corner of the window where a card comes for a moment: what went wrong, whole, and the way back from what a person
//! just did.

pub mod files;
pub mod memory;
pub mod nowhere;

use crate::{
    app::{Order, Seat, Shown, View},
    form::{button, button_wide},
    lit,
    motion::{self, Comes},
    pages::Page,
    people,
    sheet::{IS_COPIED, Look, Setter, icon_button},
    texts::{CLOSE, COPY_PATH, ERROR, FAILED, OPEN_CONVERSATION, SEE, Text},
    theme::{CONTROL_HEAD, Face, RADIUS_LG, TEXT_META, TITLEBAR, Theme, icon},
    tip,
    undo::Offer,
};
#[cfg(target_os = "android")]
use crate::{browser::Wants, texts::FILES};
use api::ThreadId;
use egui::{Area, Color32, Id, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, accesskit::Live, pos2, vec2};

const MEMORY: Text = Text("Memory settings", "Réglages mémoire");

#[cfg(target_os = "android")]
const HANDED: Text = Text(
    "Open the conversation it is for, or begin a new one.",
    "Ouvrez la conversation à laquelle l'ajouter, ou commencez-en une.",
);
#[cfg(target_os = "android")]
const ADD_HERE: Text = Text("Add here", "Ajouter ici");
#[cfg(target_os = "android")]
const READING: Text = Text("Added to the message once it is read.", "Ajouté au message dès que c'est lu.");
#[cfg(target_os = "android")]
const ELSEWHERE: Text = Text("Goes in the conversation that you chose.", "Ira dans la conversation choisie.");
#[cfg(target_os = "android")]
const PART_LOST: Text = Text(
    "Some of it was lost when Android closed Boite. Open the conversation that the rest is for, or share it again.",
    "Une partie a été perdue quand Android a fermé Boite. Ouvrez la conversation à laquelle ajouter le reste, ou partagez de nouveau.",
);
#[cfg(target_os = "android")]
const ALL_LOST: Text = Text(
    "What you shared was lost when Android closed Boite. Share it again.",
    "Ce que vous avez partagé a été perdu quand Android a fermé Boite. Partagez-le de nouveau.",
);

/// How wide a card is at most, and that of an error.
const WIDE: f32 = 440.0;
const ERROR_WIDE: f32 = 340.0;
/// Its edge on the right, the air between two cards, and where its words begin.
const EDGE: f32 = 16.0;
const GAP: f32 = 8.0;
const WORDS: f32 = 38.0;
/// How many errors wait under the last one.
const KEPT: usize = 20;
/// How long the failure of a subagent stays: its row says it too.
const BRIEF: f64 = 5.0;

/// Something that went wrong, or the conversation whose turn did, with the machine it is on.
#[derive(Clone, Debug, PartialEq)]
struct Problem {
    said: String,
    thread: Option<(Seat, ThreadId)>,
}

/// What went wrong and was not put away yet, the last at the end.
#[derive(Debug, Default)]
pub struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, problem: Problem) {
        self.0.retain(|other| *other != problem);
        self.0.push(problem);
        self.0.drain(..self.0.len().saturating_sub(KEPT));
    }

    pub fn say(&mut self, said: impl Into<String>) {
        self.add(Problem { said: said.into(), thread: None });
    }

    /// A turn of this conversation failed. The conversation says why.
    pub fn failed(&mut self, thread: (Seat, ThreadId), title: String) {
        self.add(Problem { said: title, thread: Some(thread) });
    }

    /// A person has this conversation in front of them.
    pub fn seen(&mut self, thread: (Seat, ThreadId)) {
        self.0.retain(|problem| problem.thread != Some(thread));
    }

    pub fn put_away(&mut self) {
        self.0.pop();
    }
}

/// What a card says and does.
struct Card<'a> {
    of: &'static str,
    mark: (char, Color32),
    ground: Color32,
    title: Option<&'a str>,
    said: &'a str,
    /// What the `i` of its title says.
    info: Option<&'a str>,
    /// Its button, and what that says when it is pointed at.
    act: Option<(&'a str, &'a str)>,
    wide: f32,
    /// Its words are on one line, however long.
    short: bool,
}

/// A contact asks something, wherever the person is but where it is listed. It is read whole before it is answered.
fn who_asks(ui: &Ui, view: &View, top: &mut f32, orders: &mut Vec<Order>) {
    let set = view.set;
    let Some(waits) = people::news(view) else { return };
    let review = set.words.say(SEE);
    let card = Card {
        of: "contact",
        mark: (icon::HANDSHAKE, set.theme.live),
        ground: set.theme.overlay(),
        title: Some(&waits.title),
        said: &waits.text,
        info: None,
        act: Some((review, review)),
        wide: WIDE,
        short: false,
    };
    match card.show(ui, set, top) {
        Some(Pressed::Act) => orders.push(waits.opens()),
        Some(Pressed::Close) => orders.push(waits.told()),
        None => {}
    }
}

#[derive(PartialEq)]
enum Pressed {
    Act,
    Close,
}

/// When the failure of a subagent that is on screen came.
#[derive(Default)]
pub struct Toasts {
    brief: Option<(ThreadId, f64)>,
    /// The card that has the keyboard, and the one that Escape closes.
    held: Option<&'static str>,
    closes: Option<&'static str>,
    /// Whether there was one in the last frame: what asks something in the other corner waits.
    pub any: bool,
    pub memory: memory::Memory,
    pub files: Option<files::Told>,
    pub nowhere: Option<nowhere::Nowhere>,
}

impl Toasts {
    /// Those of the corner, below what already stands at the top of the page.
    pub fn show(&mut self, ui: &Ui, view: &View, (offer, under): (Option<&Offer>, f32), orders: &mut Vec<Order>) {
        let (set, store) = (view.set, view.store);
        let first = (TITLEBAR + 12.0).max(under + GAP);
        let mut top = first;
        self.held = None;
        if let Some(problem) = store.problems.0.last() {
            let title = if problem.thread.is_some() { FAILED } else { ERROR };
            let open = set.words.say(OPEN_CONVERSATION);
            let card = Card {
                of: "problem",
                mark: (icon::ALERT, set.theme.danger),
                ground: set.theme.overlay().lerp_to_gamma(set.theme.danger, 0.1),
                title: Some(set.words.say(title)),
                said: &problem.said,
                info: None,
                act: problem.thread.map(|_| (open, open)),
                wide: ERROR_WIDE,
                short: problem.thread.is_some(),
            };
            match (self.shows(ui, set, &card, &mut top), problem.thread) {
                (Some(Pressed::Act), Some((seat, thread))) => {
                    orders.extend([Order::Dismiss, Order::Show(Shown::Thread(thread)).on(seat)]);
                }
                (Some(_), _) => orders.push(Order::Dismiss),
                (None, _) if self.is_over(ui, view, problem) => orders.push(Order::Dismiss),
                (None, _) => {}
            }
        }
        if let Some(offer) = offer {
            let word = offer.word(set.words);
            let hint = Offer::hint(set.words, word);
            let card = Card {
                of: "offer",
                mark: (icon::AGAIN, set.theme.muted),
                ground: set.theme.overlay(),
                title: None,
                said: offer.said(),
                info: None,
                act: Some((word, &hint)),
                wide: WIDE,
                short: false,
            };
            match self.shows(ui, set, &card, &mut top) {
                Some(Pressed::Act) => orders.push(Order::TakeBack),
                Some(Pressed::Close) => orders.push(Order::LetGo),
                None => {}
            }
        }
        #[cfg(target_os = "android")]
        self.is_handed(ui, view, &mut top);
        self.of_path(ui, set, &mut top, orders);
        self.of_files(ui, set, &mut top);
        who_asks(ui, view, &mut top, orders);
        self.short_of_memory(ui, view, &mut top, orders);
        self.any = top > first;
    }

    /// Has Escape close the card that has the keyboard. Nothing if none does.
    pub fn escape(&mut self) -> bool {
        self.closes = self.held.take();
        self.closes.is_some()
    }

    fn shows(&mut self, ui: &Ui, set: &Setter, card: &Card, top: &mut f32) -> Option<Pressed> {
        let shown = card.show(ui, set, top);
        self.after(ui, card.of, shown)
    }

    /// What was pressed on a card, or that Escape was.
    fn after(&mut self, ui: &Ui, of: &'static str, pressed: Option<Pressed>) -> Option<Pressed> {
        let focused = ui.memory(|memory| memory.focused()).and_then(|focused| ui.ctx().read_response(focused));
        if focused.is_some_and(|focused| focused.layer_id.id == layer(of)) {
            self.held = Some(of);
        }
        self.closes.take_if(|closes| *closes == of).map(|_| Pressed::Close).or(pressed)
    }

    /// What another app gave, which goes in the box of the conversation that is opened next.
    #[cfg(target_os = "android")]
    fn is_handed(&mut self, ui: &Ui, view: &View, top: &mut f32) {
        let pass = ui.ctx().cumulative_pass_nr();
        let (set, Some(about)) = (view.set, crate::browser::handed(|handed| handed.about(pass))) else { return };
        let is_none = about.is_cut && about.first.is_none() && about.files == 0;
        let title = if about.files > 1 { Some(set.words.fill(FILES, about.files)) } else { about.first };
        let said = match about.wants {
            _ if is_none => ALL_LOST,
            Wants::Place if about.is_cut => PART_LOST,
            Wants::Place => HANDED,
            Wants::Time => READING,
            Wants::Return => ELSEWHERE,
        };
        let add = set.words.say(ADD_HERE);
        let card = Card {
            of: "handed",
            mark: (icon::PAPERCLIP, set.theme.accent_text),
            ground: set.theme.overlay(),
            title: title.as_deref(),
            said: set.words.say(said),
            info: None,
            act: (about.is_here && !is_none).then_some((add, add)),
            wide: WIDE,
            short: false,
        };
        match self.shows(ui, set, &card, top) {
            Some(Pressed::Act) => crate::browser::handed(|handed| handed.adds()),
            Some(Pressed::Close) => crate::browser::handed(|handed| handed.leaves()),
            None => {}
        }
    }

    /// Where a path of an answer was looked for and is not.
    fn of_path(&mut self, ui: &Ui, set: &Setter, top: &mut f32, orders: &mut Vec<Order>) {
        let Some(mut told) = self.nowhere.take() else { return };
        let now = ui.input(|input| input.time);
        let left = *told.since.get_or_insert(now) + nowhere::LINGERS - now;
        if left <= 0.0 {
            return;
        }
        ui.ctx().request_repaint_after_secs(left as f32);
        let act = set.words.say(if told.is_copied { IS_COPIED } else { COPY_PATH });
        let card = Card {
            of: "nowhere",
            mark: (icon::WARNING, set.theme.low),
            ground: set.theme.overlay().lerp_to_gamma(set.theme.low, 0.07),
            title: Some(&told.title),
            said: &told.path,
            info: None,
            act: Some((act, act)),
            wide: WIDE,
            short: false,
        };
        let pressed = self.shows(ui, set, &card, top);
        if pressed == Some(Pressed::Act) {
            orders.push(Order::Copy(told.path.clone()));
            told.is_copied = true;
        }
        self.nowhere = (pressed != Some(Pressed::Close)).then_some(told);
    }

    /// What became of the files when what was said was taken back.
    fn of_files(&mut self, ui: &Ui, set: &Setter, top: &mut f32) {
        let Some(told) = self.files.take() else { return };
        let card = Card {
            of: "files",
            mark: (told.mark, set.theme.muted),
            ground: set.theme.overlay(),
            title: Some(told.title),
            said: &told.said,
            info: None,
            act: None,
            wide: WIDE,
            short: false,
        };
        let pressed = self.shows(ui, set, &card, top);
        self.files = pressed.is_none().then_some(told);
    }

    /// What was stopped or held back for it, with the way to its limits.
    fn short_of_memory(&mut self, ui: &Ui, view: &View, top: &mut f32, orders: &mut Vec<Order>) {
        let set = view.set;
        let Some(told) = self.memory.told(set.words, view.shown) else { return };
        let settings = set.words.say(MEMORY);
        let card = Card {
            of: "memory",
            mark: (icon::ALERT, if told.title.is_some() { set.theme.danger } else { set.theme.muted }),
            ground: set.theme.overlay(),
            title: told.title.as_deref(),
            said: &told.said,
            info: told.each.as_deref(),
            act: Some((settings, settings)),
            wide: WIDE,
            short: false,
        };
        let shown = card.show(ui, set, top);
        let Some(pressed) = self.after(ui, card.of, shown) else { return };
        self.memory.put_away(view.shown);
        if pressed == Pressed::Act {
            orders.push(Order::Setting(Page::Resources, Some("memoryProtection")));
        }
    }

    /// Whether this is the failure of a subagent that was there long enough.
    fn is_over(&mut self, ui: &Ui, view: &View, problem: &Problem) -> bool {
        let of_crew = |(seat, id): &(Seat, ThreadId)| {
            let thread = view.machines.store(*seat).and_then(|store| store.thread(*id));
            thread.is_some_and(|thread| thread.parent_thread_id.is_some())
        };
        let Some((_, thread)) = problem.thread.filter(of_crew) else { return false };
        let now = ui.input(|input| input.time);
        let since = self.brief.filter(|(of, _)| *of == thread).map_or(now, |(_, since)| since);
        self.brief = Some((thread, since));
        let left = since + BRIEF - now;
        if left <= 0.0 {
            self.brief = None;
            return true;
        }
        ui.ctx().request_repaint_after_secs(left as f32);
        false
    }
}

/// What a card is drawn on.
fn layer(of: &'static str) -> Id {
    Id::unique(("toast", of))
}

impl Card<'_> {
    /// Draws it there, and says where the next one begins and what was pressed.
    fn show(&self, ui: &Ui, set: &Setter, top: &mut f32) -> Option<Pressed> {
        let (theme, window) = (set.theme, ui.ctx().content_rect());
        let most = self.wide.min(window.width() - 24.0);
        let room = most - WORDS - GAP - CONTROL_HEAD - 6.0;
        let width = if self.short { f32::INFINITY } else { room };
        let ink = if self.title.is_some() { theme.muted } else { theme.foreground };
        let format = Theme::text(Face::Text, TEXT_META, ink);
        let said = if self.short { set.line(self.said, format, room) } else { set.text(self.said, format, width) };
        let title = self
            .title
            .map(|title| set.line(title, Theme::text(Face::Title, TEXT_META, theme.foreground), room - tip::ROOM));
        let act = self.act.map(|(name, _)| button_wide(set, name));
        // The button follows the words when both have room on a line, and goes under them otherwise.
        let beside = act.filter(|wide| title.is_none() && said.rows.len() == 1 && said.size().x + 10.0 + wide <= room);
        let head = title.as_ref().map_or(0.0, |title| title.size().y + 2.0);
        let shown = said.size().y.min((window.height() * 0.4).min(320.0));
        let under = if act.is_some() && beside.is_none() { CONTROL_HEAD + 4.0 } else { 0.0 };
        let wide = match (self.title, beside) {
            (Some(_), _) => most,
            (None, Some(wide)) => most - room + said.size().x + 10.0 + wide,
            (None, None) => most - room + said.size().x.max(act.unwrap_or_default()),
        };
        let size = vec2(wide, (head + shown + 23.0 + under).max(44.0));
        let place = Rect::from_min_size(pos2(window.right() - EDGE - wide, *top), size);
        *top = place.bottom() + GAP;
        motion::comes(ui.ctx(), layer(self.of), Comes::Risen);
        let area = Area::new(layer(self.of)).order(egui::Order::Foreground).constrain(false);
        let pressed = area.fixed_pos(place.min).show(ui.ctx(), |ui| {
            ui.allocate_rect(place, Sense::hover());
            ui.painter().add(theme.shadow().as_shape(place, RADIUS_LG));
            ui.painter().rect_filled(place, RADIUS_LG, self.ground);
            let first = place.min + vec2(WORDS, 11.5);
            let line = title.as_ref().map_or(said.rows[0].height(), |title| title.size().y);
            let mark = set.icon(self.mark.0, 16.0, self.mark.1);
            ui.painter().galley(pos2(place.left() + 12.0, first.y + (line - mark.size().y) / 2.0), mark, self.mark.1);
            if let Some(title) = title {
                let end = first + vec2(title.size().x, line / 2.0);
                let told =
                    ui.interact(Rect::from_min_size(first, title.size()), ui.scope_id().with("title"), Sense::hover());
                told.widget_info(|| WidgetInfo::labeled(Role::Label, true, title.text()));
                ui.painter().galley(first, title, theme.foreground);
                if let Some(info) = self.info {
                    tip::show(ui, set, end, self.title.unwrap_or_default(), &[("", info)]);
                }
            }
            let words = Rect::from_min_size(first + vec2(0.0, head), vec2(room.min(wide - WORDS), shown));
            ui.scope_builder(UiBuilder::new().max_rect(words).id_salt("words"), |ui| {
                ScrollArea::vertical().max_height(shown).show(ui, |ui| {
                    let told = lit::label(ui, said);
                    ui.ctx().accesskit_node_builder(told.id, |node| {
                        node.set_live(if self.title.is_some() { Live::Assertive } else { Live::Polite });
                    });
                });
            });
            let close = pos2(place.right() - 6.0 - CONTROL_HEAD / 2.0, place.top() + 6.0 + CONTROL_HEAD / 2.0);
            let closed = icon_button(ui, set, close, icon::CLOSE, 14.0, set.words.say(CLOSE), true);
            let acts = self.act.zip(act).is_some_and(|((name, hint), wide)| {
                let at = match beside {
                    Some(_) => pos2(close.x - CONTROL_HEAD / 2.0 - GAP - wide, place.top() + 6.0),
                    None => pos2(first.x, place.bottom() - 6.0 - CONTROL_HEAD),
                };
                let place = Rect::from_min_size(at, vec2(wide, CONTROL_HEAD));
                if hint != name {
                    ui.interact(place, Id::unique(("hint", self.of)), Sense::hover()).on_hover_text(hint);
                }
                button(ui, set, place, (self.of, name), Look::Outline)
            });
            acts.then_some(Pressed::Act).or(closed.then_some(Pressed::Close))
        });
        pressed.inner
    }
}
