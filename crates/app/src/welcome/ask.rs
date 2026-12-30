//! The one question about what is counted, in the corner of a conversation: asked once, at a quiet moment after an
//! answer. Nothing is sent before one of its buttons is pressed, and closing it puts it off for good.

use crate::{
    app::{Order, View},
    ask::Ask,
    facts::Fact,
    pages::policy,
    phone,
    sheet::{Look, icon_button, part, press},
    store::News,
    texts::{NOT_NOW, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    tip,
};
use api::{
    Empty, ThreadId,
    policy::Rule,
    telemetry::{Choice, Configure, Get, Mode},
    threads::ThreadStatus,
};
use egui::{Area, Id, Order as Layer, Pos2, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use std::{collections::HashSet, time::Duration};

const LABEL: Text = Text("Usage analytics", "Statistiques d'usage");
const TITLE: Text = Text("Help improve Boite?", "Aider à améliorer Boite\u{a0}?");
const BODY: Text = Text(
    "Anonymous counters tell us what to fix first. Your messages, files and accounts never leave this computer. Nothing is sent until you choose.",
    "Des compteurs anonymes nous disent quoi corriger en premier. Vos messages, fichiers et comptes ne quittent jamais cet ordinateur. Rien n'est envoyé tant que vous n'avez pas choisi.",
);
const COUNTED: Text = Text(
    "Your choice is counted anonymously (except turning analytics off).",
    "Votre choix est compté anonymement (sauf pour le refus).",
);
/// Each answer, and what it means where there is something to say.
const ANSWERS: [(Mode, Text, Option<Text>); 3] = [
    (
        Mode::Basic,
        Text("Counters only", "Compteurs seulement"),
        Some(Text(
            "Count active installations, launches, conversations and turn outcomes. Usage identifiers change daily; a separate identifier counts active installations only.",
            "Compter les installations actives, lancements, conversations et résultats des tours. Les identifiants d'usage changent chaque jour\u{a0}; un identifiant distinct compte uniquement les installations.",
        )),
    ),
    (
        Mode::Enhanced,
        Text("Counters and models", "Compteurs et modèles"),
        Some(Text(
            "Share selected public models, reasoning level, speed and permission modes, durations and token volumes with a stable random installation ID. Private models are grouped as other. Turning this off requests deletion of its profile and events.",
            "Partager les modèles publics choisis, le niveau de raisonnement, les modes de vitesse et de permission, les durées et les volumes de jetons avec un identifiant aléatoire stable. Les modèles privés sont regroupés sous «\u{a0}autre\u{a0}». Désactiver demande la suppression du profil et de ses événements.",
        )),
    ),
    (Mode::Off, Text("No analytics", "Aucune statistique"), None),
];

/// How long the conversation in front rests before the question comes, in seconds.
const CALM: f64 = 6.0;
const WIDE: f32 = 380.0;
/// How tall it is taken for until it was drawn.
const TALL: f32 = 210.0;

#[derive(Default)]
pub struct Census {
    /// The conversations at work in the last frame: one that stops has answered.
    ran: HashSet<ThreadId>,
    answered: bool,
    /// Since when nothing happens in front.
    calm: Option<f64>,
    /// The core was asked whether somebody chose, once for each quiet moment.
    asked: bool,
    /// The answer of the person is on its way.
    sent: bool,
}

impl Census {
    /// Draws it once its moment came, over that corner. Says whether the person put it off.
    pub fn show(&mut self, ui: &Ui, view: &View, (corner, free): (Pos2, bool), orders: &mut Vec<Order>) -> bool {
        let works = |status| !matches!(status, ThreadStatus::Idle | ThreadStatus::Error);
        let now: HashSet<_> = view.store.threads.iter().filter(|row| works(row.status)).map(|row| row.id).collect();
        self.answered |= self.ran.iter().any(|id| !now.contains(id) && view.store.thread(*id).is_some());
        self.ran = now;
        let rests = view.thread().is_some_and(|thread| !works(thread.status));
        let theirs = policy::lock(view, &[Rule::Analytics]).is_some();
        if !(self.answered && rests && free && view.store.connected && !theirs) {
            (self.calm, self.asked) = (None, false);
            return false;
        }
        let time = ui.input(|input| input.time);
        let since = *self.calm.get_or_insert(time);
        if !self.asked {
            if time < since + CALM {
                ui.request_repaint_after(Duration::from_secs_f64(since + CALM - time));
            } else {
                self.asked = true;
                orders.push(Order::learn::<Get>(Empty {}));
            }
            return false;
        }
        let state = view.store.facts.of::<Get>();
        let refused = state.as_ref().and_then(|state| state.as_ref().err().copied());
        // One that could not be read asks nothing. One that could not be written says why.
        let waits = matches!(state, Some(Ok(state)) if state.undecided && state.configured);
        self.sent &= refused.is_none();
        if waits || (refused.is_some() && ui.data(|data| data.get_temp::<f32>(tall())).is_some()) {
            // A phone on its side has no room for it over the box: it waits until it is held upright.
            let height = ui.data(|data| data.get_temp(tall())).unwrap_or(TALL);
            let top = ui.ctx().content_rect().top() + phone::HEAD;
            if phone::is_on(ui.ctx()) && corner.y - height < top {
                return false;
            }
            return self.card(ui, view, corner, refused, orders);
        }
        false
    }

    fn card(&mut self, ui: &Ui, view: &View, corner: Pos2, refused: Option<&str>, orders: &mut Vec<Order>) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let height = ui.data(|data| data.get_temp(tall())).unwrap_or(TALL);
        // On a phone it takes what the window has, over the box.
        let side = if phone::is_on(ui.ctx()) { (ui.ctx().content_rect().width() - 24.0).min(WIDE) } else { WIDE };
        let corner = if side < WIDE { pos2(ui.ctx().content_rect().right() - 12.0, corner.y) } else { corner };
        let from = corner - vec2(side, height);
        let mut later = false;
        Area::new(Id::unique("counted")).order(Layer::Middle).fixed_pos(from).show(ui.ctx(), |ui| {
            let place = Rect::from_min_size(from, vec2(side, height));
            let held = ui.allocate_rect(place, Sense::hover());
            held.widget_info(|| WidgetInfo::labeled(Role::Region, true, words.say(LABEL)));
            ui.painter().add(theme.shadow().as_shape(place, RADIUS_LG));
            ui.painter().rect(
                place,
                RADIUS_LG,
                theme.card,
                Theme::hairline(theme.card.blend(theme.border)),
                StrokeKind::Inside,
            );
            let (left, wide) = (place.left() + 16.0, side - 32.0);
            let read = |id: &str, top: f32, text: &str, (face, size, ink), wide: f32| {
                let said = set.text(text, Theme::text(face, size, ink), wide);
                let at = Rect::from_min_size(pos2(left, top), said.size());
                let told = ui.interact(at, Id::unique("counted").with(id), Sense::hover());
                told.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
                ui.painter().galley(at.min, said, ink);
                at
            };
            let title = (Face::Title, TEXT_BODY, theme.foreground);
            let head = read("title", place.top() + 14.0, words.say(TITLE), title, wide - 60.0);
            let hints: Vec<_> =
                ANSWERS.iter().filter_map(|(_, name, hint)| Some((words.say(*name), words.say((*hint)?)))).collect();
            tip::show(ui, set, pos2(head.right() + 6.0, head.center().y), words.say(LABEL), &hints);
            let shut = pos2(place.right() - 22.0, head.center().y);
            later = icon_button(ui, set, shut, icon::CLOSE, 15.0, words.say(NOT_NOW), true);
            let body = read("body", head.bottom() + 6.0, words.say(BODY), (Face::Text, TEXT_META, theme.muted), wide);
            let mut at = pos2(left, body.bottom() + 12.0);
            let mut buttons = part(ui, Id::unique("counted answers"), place);
            if self.sent {
                buttons.disable();
            }
            for (mode, name, _) in ANSWERS {
                let ink = (Face::Text, TEXT_META, theme.foreground);
                let said = set.line(words.say(name), Theme::text(ink.0, ink.1, ink.2), wide);
                let size = vec2(said.size().x + 22.0, 32.0);
                if at.x + size.x > place.right() - 16.0 {
                    at = pos2(left, at.y + 38.0);
                }
                let spot = Rect::from_min_size(at, size);
                let id = Id::unique("counted").with(name.0);
                if press(&buttons, id, spot, words.say(name), Look::Outline, theme).clicked() {
                    self.sent = true;
                    let params = Choice { mode, count_choice: true };
                    let told = |answer| News::Learned(Fact::of::<Get>(answer));
                    orders.push(Order::Ask(Ask::of::<Configure>(params, told)));
                }
                buttons.painter().galley(spot.center() - said.size() / 2.0, said, theme.foreground);
                at.x = spot.right() + 6.0;
            }
            let mut end = read("fine", at.y + 42.0, words.say(COUNTED), (Face::Text, 12.0, theme.subtle), wide);
            if let Some(reason) = refused {
                end = read("refused", end.bottom() + 6.0, reason, (Face::Text, TEXT_META, theme.danger), wide);
            }
            let is = end.bottom() + 14.0 - place.top();
            if (is - height).abs() > 0.5 {
                ui.request_discard("the height of the question");
            }
            ui.data_mut(|data| data.insert_temp(tall(), is));
        });
        later
    }
}

/// Where its height is kept, once it showed.
fn tall() -> Id {
    Id::unique("counted tall")
}
