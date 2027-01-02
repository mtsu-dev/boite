//! What shows of a dictation beside its words: its button next to the one that sends, a pill at the corner of the box with
//! how it sounds, and what went wrong under what is written. The pill goes where the person goes while they speak.

use super::{Dictation, Ear, MUTE, Stage, Why, Wish, spectrum::Moves};
use crate::{
    app::{Order, View},
    menu,
    pages::Page,
    phone,
    sheet::{self, Look, Setter, press, spinner},
    texts::{self, Text},
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::speech::Engine;
use egui::{
    Area, Context, Galley, Id, Pos2, Rect, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Live as Told,
    pos2, vec2,
};
use serde_json::Value;
use std::sync::Arc;

const DICTATE: Text = Text("Dictate", "Dicter");
const FINISH: Text = Text("Finish dictation", "Terminer la dictée");
const NOTES: Text = Text("Record a voice note", "Enregistrer une note vocale");
const ATTACHES: Text = Text("Stop and attach voice note", "Terminer et joindre la note vocale");
const RECORDS: Text = Text("Recording a voice note", "Enregistrement d'une note vocale");
const HERE: Text = Text("On this core only", "Sur ce cœur uniquement");
const THERE: Text = Text("Transcribed by your API provider", "Transcrit par votre fournisseur d'API");
const LISTENS: Text = Text("Listening", "Écoute");
const WRITES: Text = Text("Transcribing", "Transcription");
const QUIET: Text = Text(
    "The model gave no words. Boite starts it again and keeps listening: nothing you say is lost.",
    "Le modèle n'a pas donné de mots. Boite le relance et continue d'écouter\u{a0}: rien de ce que vous dites n'est perdu.",
);
const SETUP: Text = Text(
    "Dictation is not set up on this machine yet. Open Voice settings to set it up in one click.",
    "La dictée n'est pas encore configurée sur cette machine. Ouvrez les réglages Voix pour le faire en un clic.",
);
const LEFT: Text = Text(
    "Voice uses an API provider now. \"Retry transcription\" sends it this recording.",
    "La voix passe maintenant par un fournisseur d'API. «\u{a0}Relancer la transcription\u{a0}» lui envoie cet enregistrement.",
);
const SILENCE: Text = Text(
    "No speech was detected. Try again closer to the microphone.",
    "Aucune parole détectée. Réessayez plus près du micro.",
);
const DISCARD: Text = Text("Discard recording", "Supprimer l'enregistrement");
const AGAIN: Text = Text("Retry transcription", "Relancer la transcription");
const ELSEWHERE: Text = Text("Written in {}", "S'écrit dans {}");

/// The text that says how it goes, in the box or in the pill.
const STATE: &str = "how it is heard";
/// The line under a box, which shows beside the pill of what is said elsewhere.
const TROUBLE: &str = "why it is not heard";
const SIDE: f32 = 30.0;
/// What is between the button and the one that sends.
const BESIDE: f32 = 9.0;
const GAP: f32 = 4.0;
const TALL: f32 = 38.0;
const WAVE: Vec2 = vec2(140.0, 22.0);
const CLOCK: f32 = 30.0;
/// What is between the pill and the sides of what covers the box, and under it: buttons stand at the foot of a panel.
const INSET: Vec2 = vec2(16.0, 56.0);
/// How wide the reason of a failure is in a pill without its box, and where its words go.
const REASON: f32 = 260.0;
const TARGET: f32 = 170.0;
/// The least of both that says something, and of the wave on a phone.
const LEAST: f32 = 60.0;

/// A button that ends the pill: its icon, its name and what it asks for.
type Offer = (char, Text, Order);

/// What the pill has: why it failed or the size of its wave, where its words go and how to go there, whether there is
/// a recording, and a button.
type Parts = ((Option<Arc<Galley>>, Vec2), Option<(Arc<Galley>, String, Order)>, bool, Option<Offer>);

/// What is around the pill.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Around {
    /// A box, whose button ends it.
    Box,
    /// What covers the box.
    Cover,
    /// All of the window.
    Window,
}

/// The button that begins and ends it, and the one that listens again.
pub(super) fn dictate() -> Id {
    Id::unique("dictate")
}

pub(super) fn mend() -> Id {
    Id::unique("mend")
}

/// The button that begins and ends it, on the left of this point. Gives where it begins.
pub fn button(
    ui: &Ui,
    view: &View,
    (voice, ear): (Option<&Dictation>, &Ear),
    right: Pos2,
    orders: &mut Vec<Order>,
) -> f32 {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let shows = view.store.settings.get("window").and_then(|kept| kept.pointer("/voice/enabled"));
    // On Android the keyboard has a microphone of its own, and this app does not ask for one yet.
    if cfg!(target_os = "android") || shows.and_then(Value::as_bool) == Some(false) {
        return right.x;
    }
    // One that was said in another box is still being written there: the core listens to one at a time.
    let voice = voice.filter(|voice| voice.of == view.shown || voice.is_busy());
    let (side, beside) = if phone::is_on(ui.ctx()) { (44.0, 2.0) } else { (SIDE, BESIDE) };
    let place = Rect::from_min_size(right - vec2(beside + side, side / 2.0), Vec2::splat(side));
    let speaks = voice.is_some_and(|voice| voice.stage == Stage::Speaking);
    if let Some(voice) = voice.filter(|voice| voice.is_busy() && !speaks) {
        let waits = ui.interact(place, dictate(), Sense::hover());
        waits.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, voice.state(words).0));
        spinner(ui, place.center(), 6.5, theme.accent_text);
        return place.left();
    }
    let hears = if speaks { voice.map(|voice| voice.note) } else { ear.hears() };
    let (sign, name, wish) = match (speaks, hears == Some(true)) {
        (true, true) => (icon::CHECK, ATTACHES, Wish::Finish),
        (true, false) => (icon::CHECK, FINISH, Wish::Finish),
        (false, true) => (icon::AUDIO_LINES, NOTES, Wish::Start),
        (false, false) => (icon::MIC, DICTATE, Wish::Start),
    };
    let on = view.store.connected && hears.is_some();
    let ink = if speaks { theme.foreground } else { theme.muted };
    if speaks {
        ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
    if on {
        let look = if speaks { Look::Drawn } else { Look::Bare };
        let pressed = press(ui, dictate(), place, words.say(name), look, theme);
        if pressed.clicked() {
            orders.push(Order::Voice(wish));
        }
        let core = voice.filter(|_| speaks).and_then(|voice| voice.core.as_ref());
        let by = core.map(|core| words.say(if core.engine == Engine::Local { HERE } else { THERE }));
        pressed.on_hover_text([Some(words.say(name)), by].into_iter().flatten().collect::<Vec<_>>().join(" · "));
    }
    let mark = set.icon(sign, 16.0, if on { ink } else { theme.faint });
    ui.painter().galley(place.center() - mark.size() / 2.0, mark, ink);
    place.left()
}

/// What went wrong, under what is written.
pub struct Wrong {
    why: Arc<Galley>,
    pub tall: f32,
}

impl Wrong {
    pub fn of(voice: &Dictation, set: &Setter, wide: f32) -> Option<Self> {
        let (why, true) = voice.state(set.words) else { return None };
        let why = set.text(why, Theme::text(Face::Text, TEXT_META, set.theme.danger), wide);
        Some(Self { tall: 6.0 + why.size().y, why })
    }

    pub fn draw(self, ui: &Ui, at: Pos2) {
        read(ui, Rect::from_min_size(at, self.why.size()), TROUBLE, self.why.text().into(), Told::Assertive);
        ui.painter().galley(at, self.why, egui::Color32::PLACEHOLDER);
    }
}

/// Has this text read aloud as it changes.
fn read(ui: &Ui, place: Rect, name: &str, text: String, live: Told) {
    let told = ui.interact(place, Id::unique(name), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(live));
}

impl Dictation {
    /// How it goes, and whether that is bad news.
    fn state(&self, words: &Words) -> (String, bool) {
        let text = match &self.stage {
            Stage::Opening => texts::MIC_WAITS,
            Stage::Speaking if self.quiet.is_some() => {
                return (format!("{} {}", words.say(QUIET), self.quiet.as_deref().unwrap_or_default()), true);
            }
            Stage::Speaking if self.note => RECORDS,
            Stage::Speaking => LISTENS,
            Stage::Writing | Stage::Over if self.note => RECORDS,
            Stage::Writing | Stage::Over => WRITES,
            Stage::Failed(Why::Core(reason)) => return (reason.clone(), true),
            Stage::Failed(Why::Microphone(trouble)) => trouble.text(),
            Stage::Failed(Why::Setup) => SETUP,
            Stage::Failed(Why::Silence) => SILENCE,
            Stage::Failed(Why::Left) => LEFT,
        };
        (words.say(text).into(), !self.is_busy())
    }

    /// Whether the microphone is open.
    pub const fn is_open(&self) -> bool {
        self.microphone.is_some()
    }

    /// Whether somebody is recorded, or has just asked to be.
    pub fn records(&self, now: f64) -> bool {
        self.is_open() && now < self.heard.1 + MUTE
    }

    /// Whether the pill goes where the person goes: while it lasts, and when it failed far from its box.
    pub const fn is_out(&self) -> bool {
        self.is_busy() || self.away
    }

    pub fn is_drawn(&self, ctx: &Context) -> bool {
        self.drawn == ctx.cumulative_pass_nr()
    }

    /// The pill under the box, or over what is above it when there is no room.
    pub fn show(&mut self, ui: &Ui, view: &View, (rect, top): (Rect, f32), orders: &mut Vec<Order>) {
        let under = rect.bottom() + 8.0;
        let bottom = if under + TALL < ui.clip_rect().bottom() { under + TALL } else { top - 8.0 };
        self.stand(ui, view, (Around::Box, pos2(rect.right(), bottom), rect.width()), orders);
    }

    /// The pill in the corner of what covers the box. It is all that shows of it there, so it also ends it and says what
    /// went wrong.
    pub fn over(&mut self, ui: &Ui, view: &View, cover: Rect, orders: &mut Vec<Order>) {
        let wide = cover.width() - 2.0 * INSET.x;
        self.stand(ui, view, (Around::Cover, cover.right_bottom() - INSET, wide), orders);
    }

    /// The same in the corner of the window, over all else.
    pub fn aloft(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let window = ui.ctx().content_rect();
        let wide = window.width() - 2.0 * INSET.x;
        self.stand(ui, view, (Around::Window, window.right_bottom() - INSET, wide), orders);
    }

    /// Draws the pill on the left of this point and above it, and at most this wide.
    fn stand(&mut self, ui: &Ui, view: &View, (around, end, wide): (Around, Pos2, f32), orders: &mut Vec<Order>) {
        let set = view.set;
        let is_elsewhere = self.of != view.shown || !view.is_front();
        self.drawn = ui.ctx().cumulative_pass_nr();
        self.away = is_elsewhere || around == Around::Window;
        let speaks = self.stage == Stage::Speaking;
        let holds = self.is_busy() || self.keeps();
        let does = match &self.stage {
            Stage::Failed(Why::Setup) => Some((icon::SLIDERS, Page::Voice.name(), Order::Setting(Page::Voice, None))),
            // The button of a box ends what is said to its own machine.
            Stage::Speaking if around != Around::Box || !view.is_front() => {
                Some((icon::CHECK, if self.note { ATTACHES } else { FINISH }, Order::Voice(Wish::Finish)))
            }
            _ if self.keeps() => {
                Some((icon::AGAIN, if self.note { texts::RETRY } else { AGAIN }, Order::Voice(Wish::Again)))
            }
            _ => None,
        };
        // A button fills the round end, which cuts a text.
        let end_of = if does.is_some() { SIDE + GAP } else { 2.0 * GAP };
        let parts = [(speaks, 7.0 + GAP), (holds, CLOCK + GAP), (true, end_of), (!speaks, GAP)];
        let more: f32 = parts.iter().filter(|(on, _)| *on).map(|(_, wide)| wide).sum();
        let mut room = wide - (GAP + SIDE + 4.0 * GAP + more);
        let small = |text: String, ink, wide| set.line(text, Theme::text(Face::Text, TEXT_META, ink), wide);
        let target = is_elsewhere.then(|| {
            let of = self.of.thread().and_then(|thread| view.store.thread(thread));
            let name = of.map_or_else(|| set.words.say(texts::NEW_CONVERSATION), |thread| &thread.title);
            let name = set.words.fill(ELSEWHERE, name);
            let said = small(name.clone(), set.theme.muted, (room - LEAST - 3.0 * GAP).clamp(LEAST, TARGET));
            room -= said.size().x + 3.0 * GAP;
            (said, name, Order::Show(self.of))
        });
        // The box says it when it is there.
        let reason =
            (self.away || around == Around::Cover).then(|| self.state(set.words)).filter(|(_, is_bad)| *is_bad);
        let reason = reason.map(|(why, _)| {
            let ink = Theme::text(Face::Text, TEXT_META, set.theme.danger);
            set.text(why, ink, room.clamp(LEAST, REASON))
        });
        let wave = vec2(WAVE.x.min(room).max(LEAST), WAVE.y);
        let middle = reason.as_ref().map_or(wave, |reason| reason.size());
        let size = vec2(wide - room + middle.x, TALL.max(middle.y + 4.0 * GAP));
        let place = Rect::from_min_size(end - size, size);
        // What takes all of the window lets no click through to what is under it.
        let order = if around == Around::Window { egui::Order::Tooltip } else { egui::Order::Foreground };
        let area = Area::new(Id::unique("dictation")).order(order);
        area.fixed_pos(place.min).constrain(false).show(ui.ctx(), |ui| {
            ui.allocate_rect(place, Sense::click());
            crate::web::spare(ui, place);
            self.pill(ui, set, place, ((reason, wave), target, holds, does), orders);
        });
    }

    fn pill(
        &mut self,
        ui: &Ui,
        set: &Setter,
        place: Rect,
        ((reason, wave), target, holds, does): Parts,
        orders: &mut Vec<Order>,
    ) {
        let (theme, words, speaks) = (set.theme, set.words, self.stage == Stage::Speaking);
        let group = ui.interact(place, Id::unique("the dictation"), Sense::hover());
        group.widget_info(|| WidgetInfo::labeled(Role::Group, true, words.say(Page::Voice.name())));
        let edge = if self.is_busy() { theme.edge } else { theme.border.lerp_to_gamma(theme.danger, 0.45) };
        ui.painter().add(theme.shadow().as_shape(place, TALL / 2.0));
        ui.painter().rect(
            place,
            TALL / 2.0,
            theme.overlay(),
            Theme::hairline(theme.overlay().blend(edge)),
            StrokeKind::Inside,
        );

        let mut at = place.left_center() + vec2(GAP + SIDE / 2.0, 0.0);
        let (sign, name) = if holds { (icon::TRASH, DISCARD) } else { (icon::CLOSE, texts::CANCEL) };
        if menu::small(ui, set, Id::unique("discard"), at, sign, words.say(name)).clicked() {
            orders.push(Order::Voice(Wish::Discard));
        }
        at.x += SIDE / 2.0 + GAP;
        if speaks {
            ui.painter().circle_filled(at + vec2(3.5, 0.0), 3.5, theme.danger);
            at.x += 7.0 + GAP;
        }
        let (moves, ink) = match self.stage {
            Stage::Speaking => (Moves::Voice, theme.accent),
            Stage::Failed(_) => (Moves::Rests, theme.muted.gamma_multiply(0.7)),
            Stage::Opening | Stage::Writing | Stage::Over => (Moves::Alone, theme.muted),
        };
        at.x += GAP;
        if let Some(reason) = reason {
            let said = Rect::from_min_size(at - vec2(0.0, reason.size().y / 2.0), reason.size());
            read(ui, said, STATE, reason.text().into(), Told::Assertive);
            at.x = said.right();
            ui.painter().galley(said.min, reason, theme.danger);
        } else {
            let wave = Rect::from_min_size(at - vec2(0.0, wave.y / 2.0), wave);
            self.spectrum.show(ui, wave, moves, &self.tape, ink);
            // The box says it when it is bad news.
            if let (state, false) = self.state(words) {
                read(ui, wave, STATE, state, Told::Polite);
            }
            at.x = wave.right();
        }
        at.x += 2.0 * GAP;
        if holds {
            let (seconds, ink) = (self.tape.seconds(), if speaks { theme.foreground } else { theme.muted });
            let clock = format!("{}:{:02}", seconds / 60, seconds % 60);
            let clock = set.line(clock, Theme::text(Face::Text, TEXT_META, ink), CLOCK);
            ui.painter().galley(at + vec2(CLOCK - clock.size().x, -clock.size().y / 2.0), clock, ink);
            at.x += CLOCK + GAP;
        }
        if let Some((said, name, order)) = target {
            at.x += GAP;
            let middle = Rect::from_min_size(at - vec2(0.0, SIDE / 2.0), vec2(said.size().x + 2.0 * GAP, SIDE));
            let pressed = press(ui, Id::unique("dictated in"), middle, &name, Look::Bare, theme);
            let light = sheet::ink(ui, &pressed, theme);
            ui.painter().galley_with_override_text_color(at + vec2(GAP, -said.size().y / 2.0), said, light);
            if pressed.on_hover_text(name).clicked() {
                orders.push(order);
            }
            at.x = middle.right();
        }
        if let Some((sign, name, order)) = does {
            let center = at + vec2(SIDE / 2.0, 0.0);
            if menu::small(ui, set, mend(), center, sign, words.say(name)).clicked() {
                orders.push(order);
            }
        }
    }
}
