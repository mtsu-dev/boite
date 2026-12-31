//! A new session for a mochi, with what that takes from it said before, and a word from its person for the next one.

use crate::{
    app::{Order, View},
    facts::Mark,
    folders::{end, ends, room, whole},
    form::named,
    menu,
    sheet::{Look, Setter},
    store::News,
    texts::{CANCEL, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    MochiId, ThreadId,
    mochis::{NewSession, NewSessionParams, Who},
};
use egui::{Frame, Id, Margin, Rect, Role, Sense, StrokeKind, TextEdit, Ui, WidgetInfo, pos2, vec2};

const NEW_SESSION: Text = Text("New session", "Nouvelle session");
const TITLE: Text = Text("New session with {}?", "Nouvelle session avec {}\u{a0}?");
const BODY: Text = Text(
    "{} starts from a fresh session, without rereading the earlier messages, which stay visible in the conversation. Its memory, routines, desk and settings do not change.",
    "{} repart d’une session neuve, sans relire les messages précédents, qui restent visibles dans la conversation. Sa mémoire, ses routines, son bureau et ses réglages ne changent pas.",
);
const NOTE: Text = Text("Handoff note, optional", "Note de passation, facultative");
const NOTE_EXAMPLE: Text = Text(
    "What {} needs to know to pick up: where the work stands, what comes next.",
    "Ce que {} doit savoir pour reprendre\u{a0}: où en est le travail, la suite.",
);
const NOTE_HINT: Text = Text("Read once, with the first message.", "Lue une seule fois, au premier message.");
const AFTER: Text = Text("After this turn", "Après ce tour");
/// How many letters the core takes of it.
const MOST: usize = 4000;
const WIDE: f32 = 460.0;
const TALL: f32 = 104.0;

/// One that is about to begin again.
pub struct Afresh {
    mochi: MochiId,
    note: String,
    /// The note took the keyboard.
    held: bool,
    /// It is on its way to the core, which may refuse it.
    sent: Option<Mark>,
}

pub fn item(ui: &mut Ui, set: &Setter, mochi: MochiId, orders: &mut Vec<Order>) {
    if menu::item(ui, set, icon::MESSAGE_PLUS, set.words.say(NEW_SESSION)) {
        orders.push(Order::Afresh(mochi));
    }
}

impl Afresh {
    pub const fn of(mochi: MochiId) -> Self {
        Self { mochi, note: String::new(), held: false, sent: None }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let Some(mochi) = view.store.mochis.iter().find(|mochi| mochi.id == self.mochi) else { return false };
        if let Some(taken) = self.sent.and_then(|sent| view.store.facts.taken(sent)) {
            // What the core refuses can be sent again.
            self.sent = None;
            if taken {
                return false;
            }
        }
        let (name, works) = (&*mochi.name, mochi.thread.is_some_and(|thread| works(view, thread)));
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20));
        let shown = {
            let frame = frame.fill(view.set.theme.overlay());
            whole(ui, Id::unique("afresh"), frame, |ui| self.inside(ui, view, (name, works), orders))
        };
        !(shown.inner || shown.should_close())
    }

    /// What is in it. Says whether the person goes back.
    fn inside(&mut self, ui: &mut Ui, view: &View, (name, works): (&str, bool), orders: &mut Vec<Order>) -> bool {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let wide = WIDE.min(room(ui.ctx()).x);
        let small = Theme::text(Face::Text, TEXT_META, theme.muted);
        let title = Theme::text(Face::Title, TEXT_BODY + 2.0, theme.foreground);
        for (text, look, ink) in [
            (words.fill(TITLE, name), title, theme.foreground),
            (words.fill(BODY, name), small.clone(), theme.muted),
            (words.say(NOTE).into(), Theme::text(Face::Medium, TEXT_META, theme.foreground), theme.foreground),
        ] {
            read(ui, set, &text, look, ink);
        }
        let field = ui.allocate_response(vec2(wide, TALL), Sense::hover()).rect;
        ui.painter().rect(field, RADIUS_MD, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        let id = Id::unique("handover note");
        let example = words.fill(NOTE_EXAMPLE, name);
        let edit = TextEdit::multiline(&mut self.note)
            .id(id)
            .font(Theme::text(Face::Text, TEXT_BODY, theme.foreground).font_id)
            .text_color(theme.foreground)
            .hint_text(egui::RichText::new(example).color(theme.suggestion))
            .char_limit(MOST)
            .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8)))
            .desired_width(wide);
        let inside = Rect::from_min_max(field.min + vec2(0.0, 2.0), field.max - vec2(0.0, 2.0));
        let mut lines = ui.new_child(egui::UiBuilder::new().max_rect(inside));
        let scroll = egui::ScrollArea::vertical().id_salt("handover note").max_height(inside.height());
        let said = scroll.show(&mut lines, |ui| ui.add(edit)).inner;
        let note = self.note.clone();
        said.widget_info(|| WidgetInfo { role: Role::MultilineTextInput, ..named(words.say(NOTE), &note) });
        // The box of the conversation had the keyboard until now.
        if !std::mem::replace(&mut self.held, true) {
            said.request_focus();
        }
        let long = self.note.chars().count();
        let count = if long > 0 { format!(" · {long} / {MOST}") } else { String::new() };
        read(ui, set, &format!("{}{count}", words.say(NOTE_HINT)), small, theme.muted);
        let names = [if works { AFTER } else { NEW_SESSION }, CANCEL].map(|name| words.say(name));
        let (places, tall) = ends(set, &names, wide);
        let foot = ui.allocate_response(vec2(wide, tall + 6.0), Sense::hover()).rect.right_bottom();
        let does = end(ui, set, foot, names[0], Look::Primary).1;
        let stays = end(ui, set, foot + places[1], names[1], Look::Bare).1;
        if does && self.sent.is_none() {
            let who = Who { agent_id: Some(self.mochi), thread_id: None };
            let note = Some(self.note.trim()).filter(|note| !note.is_empty()).map(Into::into);
            let mark = *self.sent.insert(Mark::next());
            orders.push(Order::hands::<NewSession>(mark, NewSessionParams { who, note }, |_| News::Done));
        }
        stays
    }
}

/// Whether its session has to end a turn first.
fn works(view: &View, thread: ThreadId) -> bool {
    view.store.thread(thread).is_some_and(|thread| thread.running_since.is_some())
}

/// A paragraph that a person can have read to them.
fn read(ui: &mut Ui, set: &Setter, text: &str, look: egui::TextFormat, ink: egui::Color32) {
    let wide = WIDE.min(room(ui.ctx()).x);
    let galley = set.text(text, look, wide);
    let place = ui.allocate_response(vec2(wide, galley.size().y + 6.0), Sense::hover());
    place.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(pos2(place.rect.left(), place.rect.top()), galley, ink);
}
