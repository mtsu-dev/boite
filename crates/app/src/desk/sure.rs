//! What is asked again before it is done.

use super::{Wish, away::RESTART};
use crate::{
    app::Order,
    folders::{end, end_id},
    sheet::{Look, Setter},
    texts::{CANCEL, DELETE, STOP, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
};
use egui::{Frame, Id, Margin, Modal, Sense, Ui, WidgetInfo, accesskit::Role, pos2, vec2};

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
    /// How many agents work.
    working: usize,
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
            working: 0,
        }
    }

    /// Before something that has this title and this body: `does` says what it is.
    pub fn of(title: String, body: String, does: Text, order: Order) -> Self {
        Self { title, body, does, stays: CANCEL, order, is_plain: false, working: 0 }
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
            working: 0,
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
            working: 0,
        }
    }

    /// Before work of agents is stopped, by its button of the same name.
    pub fn stop(title: String, body: String, order: Order) -> Self {
        Self { title, body, does: STOP, stays: CANCEL, order, is_plain: false, working: 0 }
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
            working,
        }
    }

    /// The agents go on while the question waits. What it says never goes up.
    pub fn count(&mut self, words: &crate::Words, working: usize) {
        if working > 0 && working < self.working {
            *self = Self::close(words, working, false);
        }
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) -> bool {
        let (theme, words) = (set.theme, set.words);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.surface_2);
        let shown = Modal::new(Id::unique("sure")).frame(frame).show(ui.ctx(), |ui| {
            let title = set.text(&*self.title, Theme::text(Face::Title, TEXT_BODY + 2.0, theme.foreground), WIDE);
            let body = set.text(&*self.body, Theme::text(Face::Text, TEXT_META, theme.muted), WIDE);
            let below = title.size().y + 10.0;
            let size = vec2(WIDE, below + body.size().y + 20.0 + 34.0);
            let area = ui.allocate_response(size, Sense::hover()).rect;
            let above = area.with_max_y(area.top() + title.size().y);
            let under = area.with_min_y(area.top() + below).with_max_y(area.top() + below + body.size().y);
            for (place, said) in [(above, &self.title), (under, &self.body)] {
                let read = ui.interact(place, Id::unique(("sure", said)), Sense::hover());
                read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
            }
            ui.painter().galley(area.min, title, theme.foreground);
            ui.painter().galley(pos2(area.left(), area.top() + below), body, theme.muted);
            let does = end(ui, set, area.right_bottom(), words.say(self.does), Look::Primary);
            let stays = end(ui, set, does.0 - vec2(8.0, 0.0), words.say(self.stays), Look::Bare);
            let [first, other] = if self.is_plain { [self.does, self.stays] } else { [self.stays, self.does] }
                .map(|name| end_id(words.say(name)));
            ui.memory_mut(|memory| {
                // What was written in behind the question has it otherwise.
                if !memory.focused().is_some_and(|id| id == first || id == other) {
                    memory.request_focus(first);
                }
            });
            (does.1, stays.1)
        });
        let (is_yes, stays) = shown.inner;
        orders.extend(is_yes.then(|| self.order.clone()));
        !(is_yes || stays || shown.should_close())
    }
}
