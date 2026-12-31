//! What is asked again before it is done.

use super::{Wish, away::RESTART};
use crate::{
    app::Order,
    folders::{end, end_id, ends, room},
    form,
    sheet::{Look, Setter},
    texts::{CANCEL, DELETE, STOP, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme},
};
use egui::{
    FontId, Frame, Id, Key, Margin, Modal, Rect, Sense, StrokeKind, TextEdit, Ui, WidgetInfo, accesskit::Role, pos2,
    vec2,
};

const AGENTS_STAY: Text = Text(
    "Boite will restart the local engine. Agents and terminals keep working meanwhile.",
    "Boite va relancer le moteur local. Les agents et les terminaux continuent pendant ce temps.",
);
const CLOSE_BOITE: Text = Text("Close Boite?", "Fermer Boite ?");
const ONE_WORKS: Text = Text(
    "1 agent is still working or waiting. Are you sure you want to close Boite?",
    "1 agent travaille encore ou est en attente. Êtes-vous sûr de vouloir fermer Boite ?",
);
const MANY_WORK: Text = Text(
    "{} agents are still working or waiting. Are you sure you want to close Boite?",
    "{} agents travaillent encore ou sont en attente. Êtes-vous sûr de vouloir fermer Boite ?",
);
const UNKNOWN: Text =
    Text("Whether agents are working could not be checked.", "Impossible de vérifier si des agents travaillent.");
const ENGINE_STAYS: Text = Text(
    "Resident engines keep working after the app closes.",
    "Les moteurs résidents continuent de travailler après la fermeture.",
);
const CLOSES: Text = Text("Close Boite", "Fermer Boite");
const STAYS_OPEN: Text = Text("Keep open", "Garder ouvert");
const DELETE_THREAD: Text = Text("Delete \"{}\"?", "Supprimer «\u{a0}{}\u{a0}» ?");
const ERASES: Text =
    Text("Erases this incognito conversation for good", "Efface cette conversation incognito pour de bon");
const NIGHTLY: Text = Text("Switch to Nightly?", "Passer à Nightly ?");
const NIGHTLY_ABOUT: Text = Text(
    "Nightly builds are unstable. They are meant for developers and for people who want to contribute or test new features. Going back to Release can wait for the next Release, when Nightly has changed how your data is stored. Back up your Boite data first.",
    "Les versions Nightly sont instables. Elles s'adressent aux développeurs et aux personnes qui veulent contribuer ou tester les nouveautés. Revenir à Release peut devoir attendre la prochaine Release, quand Nightly a changé la façon dont vos données sont stockées. Sauvegardez d'abord vos données Boite.",
);
const TO_NIGHTLY: Text = Text("Switch to Nightly", "Passer à Nightly");
const STAYS_STABLE: Text = Text("Stay on Release", "Rester sur Release");
const WIDE: f32 = 420.0;
/// How tall the field is, with its name and the air over them.
const FIELD: f32 = 76.0;
const TYPED: &str = "sure typed";

#[derive(Clone, Debug)]
pub struct Sure {
    title: String,
    body: String,
    /// What does it, and what goes back.
    does: Text,
    stays: Text,
    order: Order,
    /// The keyboard starts on what does it. Where a slip would cost something, on what goes back.
    is_plain: bool,
    /// Something else that can be done instead.
    instead: Option<(Text, Order)>,
    /// How many agents work.
    working: usize,
    /// What has to be written before it is done, what its field is called, and what is written.
    typed: Option<(String, Text, String)>,
}

impl Sure {
    pub fn restart(words: &crate::Words) -> Self {
        Self {
            title: words.say(RESTART).into(),
            body: words.say(AGENTS_STAY).into(),
            does: RESTART,
            stays: CANCEL,
            order: Order::Desk(Wish::RestartNow),
            is_plain: true,
            instead: None,
            working: 0,
            typed: None,
        }
    }

    /// Before something that has this title and this body: `does` says what it is.
    pub fn of(title: String, body: String, does: Text, order: Order) -> Self {
        Self { title, body, does, stays: CANCEL, order, is_plain: false, instead: None, working: 0, typed: None }
    }

    /// It is done only once this was written, as it is, in a field of that name.
    pub fn once(mut self, name: Text, written: &str) -> Self {
        self.typed = Some((written.into(), name, String::new()));
        self
    }

    /// Before a Boite follows Nightly, which this order has it do.
    pub fn nightly(words: &crate::Words, order: Order) -> Self {
        Self {
            title: words.say(NIGHTLY).into(),
            body: words.say(NIGHTLY_ABOUT).into(),
            does: TO_NIGHTLY,
            stays: STAYS_STABLE,
            order,
            is_plain: false,
            instead: None,
            working: 0,
            typed: None,
        }
    }

    /// Before a conversation that is kept nowhere is erased, by a key that puts the others away.
    pub fn erase(words: &crate::Words, title: &str, order: Order) -> Self {
        Self {
            title: words.fill(DELETE_THREAD, title),
            body: words.say(ERASES).into(),
            does: DELETE,
            stays: CANCEL,
            order,
            is_plain: false,
            instead: None,
            working: 0,
            typed: None,
        }
    }

    /// The same, where the person may also do this instead.
    pub fn or(self, name: Text, order: Order) -> Self {
        Self { instead: Some((name, order)), ..self }
    }

    /// Before work of agents is stopped, by its button of the same name.
    pub fn stop(title: String, body: String, order: Order) -> Self {
        Self { title, body, does: STOP, stays: CANCEL, order, is_plain: false, instead: None, working: 0, typed: None }
    }

    /// Before the window goes while `working` agents work. Whether some do may be `unknown`.
    pub fn close(words: &crate::Words, working: usize, unknown: bool) -> Self {
        let agents = match working {
            0 => None,
            1 => Some(words.say(ONE_WORKS).to_string()),
            many => Some(words.fill(MANY_WORK, many)),
        };
        let unknown = unknown.then(|| words.say(UNKNOWN).to_string());
        let body: Vec<_> = agents.into_iter().chain(unknown).chain([words.say(ENGINE_STAYS).into()]).collect();
        Self {
            title: words.say(CLOSE_BOITE).into(),
            body: body.join("\n\n"),
            does: CLOSES,
            stays: STAYS_OPEN,
            order: Order::Desk(Wish::Leave),
            is_plain: false,
            instead: None,
            working,
            typed: None,
        }
    }

    /// The agents go on while the question waits. What it says never goes up.
    pub fn count(&mut self, words: &crate::Words, working: usize) {
        if working > 0 && working < self.working {
            *self = Self::close(words, working, false);
        }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) -> bool {
        let (theme, words) = (set.theme, set.words);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.overlay());
        let shown = Modal::new(Id::unique("sure")).frame(frame).show(ui.ctx(), |ui| {
            let wide = WIDE.min(room(ui.ctx()).x);
            let title = set.text(&*self.title, Theme::text(Face::Title, TEXT_BODY + 2.0, theme.foreground), wide);
            let body = set.text(&*self.body, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
            let below = title.size().y + 10.0;
            let field = if self.typed.is_some() { FIELD } else { 0.0 };
            let instead = self.instead.as_ref().map(|(name, _)| words.say(*name));
            let names = [Some(words.say(self.does)), instead, Some(words.say(self.stays))];
            let (places, tall) = ends(set, &names.into_iter().flatten().collect::<Vec<_>>(), wide);
            let size = vec2(wide, below + body.size().y + field + 20.0 + tall);
            let area = ui.allocate_response(size, Sense::hover()).rect;
            let above = area.with_max_y(area.top() + title.size().y);
            let under = area.with_min_y(area.top() + below).with_max_y(area.top() + below + body.size().y);
            for (place, said) in [(above, &self.title), (under, &self.body)] {
                let read = ui.interact(place, Id::unique(("sure", said)), Sense::hover());
                read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
            }
            ui.painter().galley(area.min, title, theme.foreground);
            ui.painter().galley(pos2(area.left(), area.top() + below), body, theme.muted);
            let place = Rect::from_min_size(pos2(area.left(), under.bottom() + 16.0), vec2(wide, FIELD - 16.0));
            let mut entered = false;
            let is_ready = self.typed.as_mut().is_none_or(|typed| {
                entered = writes(ui, set, place, typed);
                typed.2.trim() == typed.0.trim()
            });
            let does = words.say(self.does);
            let foot = area.right_bottom();
            let does = ui.add_enabled_ui(is_ready, |ui| end(ui, set, foot, does, Look::Primary)).inner;
            let instead = instead.map(|name| (end(ui, set, foot + places[1], name, Look::Outline), end_id(name)));
            let stays = end(ui, set, foot + places[places.len() - 1], words.say(self.stays), Look::Bare);
            let [first, other] = if self.is_plain { [self.does, self.stays] } else { [self.stays, self.does] }
                .map(|name| end_id(words.say(name)));
            let first = if self.typed.is_some() { Id::unique(TYPED) } else { first };
            let [stay, does_id] = [self.stays, self.does].map(|name| end_id(words.say(name)));
            ui.memory_mut(|memory| {
                // What was written in behind the question has it otherwise.
                let known = [Some(first), Some(other), Some(stay), Some(does_id), instead.map(|(_, id)| id)];
                if !memory.focused().is_some_and(|id| known.contains(&Some(id))) {
                    memory.request_focus(first);
                }
            });
            (is_ready && (does.1 || entered), stays.1, instead.is_some_and(|(instead, _)| instead.1))
        });
        let (is_yes, stays, is_other) = shown.inner;
        orders.extend(is_yes.then(|| self.order.clone()));
        orders.extend(self.instead.iter().filter(|_| is_other).map(|(_, order)| order.clone()));
        !(is_yes || is_other || stays || shown.should_close())
    }
}

/// The field in which a name is written again. Says whether Enter was pressed there.
fn writes(ui: &mut Ui, set: &Setter, place: Rect, (_, name, written): &mut (String, Text, String)) -> bool {
    let theme = set.theme;
    let name = set.words.say(*name);
    let said = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), place.width());
    ui.painter().galley(place.min, said, theme.foreground);
    let room = place.with_min_y(place.bottom() - 36.0);
    let id = Id::unique(TYPED);
    let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.accent } else { theme.edge };
    ui.painter().rect(room, RADIUS_MD, theme.surface_2, Theme::hairline(edge), StrokeKind::Inside);
    let edit = TextEdit::singleline(written)
        .id(id)
        .font(FontId::new(TEXT_BODY, Face::Text.into()))
        .text_color(theme.foreground)
        .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8)))
        .desired_width(room.width());
    let field = ui.place(room, edit);
    field.widget_info(|| form::named(name, written));
    field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}
