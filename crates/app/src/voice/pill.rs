//! What shows of a dictation: its button beside the one that sends, what is understood so far under what is written, and
//! a pill at the corner of the box with how it sounds.

use super::{Dictation, Ear, Stage, Why, Wish, spectrum::Moves};
use crate::{
    app::{Order, View},
    menu,
    pages::Page,
    phone,
    sheet::{Look, Setter, press, spinner},
    texts::{self, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::speech::Engine;
use egui::{
    Area, Galley, Id, Pos2, Rect, Response, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Live as Told,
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
const LIVE: Text = Text("Live preview", "Aperçu en direct");
const WRITES: Text = Text("Transcribing", "Transcription");
const QUIET: Text = Text(
    "Live preview paused. Finish to transcribe the full recording.",
    "Aperçu en direct en pause. Terminez pour transcrire tout l'enregistrement.",
);
const SETUP: Text = Text(
    "Dictation is not set up on this machine yet. Open Voice settings to set it up in one click.",
    "La dictée n'est pas encore configurée sur cette machine. Ouvrez les réglages Voix pour le faire en un clic.",
);
const SILENCE: Text = Text(
    "No speech was detected. Try again closer to the microphone.",
    "Aucune parole détectée. Réessayez plus près du micro.",
);
const DISCARD: Text = Text("Discard recording", "Supprimer l'enregistrement");
const AGAIN: Text = Text("Retry transcription", "Relancer la transcription");

const SIDE: f32 = 30.0;
/// What is between the button and the one that sends.
const BESIDE: f32 = 9.0;
const GAP: f32 = 4.0;
const TALL: f32 = 38.0;
const WAVE: Vec2 = vec2(140.0, 22.0);
const CLOCK: f32 = 30.0;
/// What is between the pill and the edges of what covers the box.
const INSET: f32 = 16.0;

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
    if shows.and_then(Value::as_bool) == Some(false) {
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

/// What is understood so far, under what is written: how it goes, then the last two lines.
pub struct Live {
    state: Arc<Galley>,
    said: Option<Arc<Galley>>,
    failed: bool,
    pub tall: f32,
}

impl Live {
    pub fn of(voice: &Dictation, set: &Setter, wide: f32) -> Self {
        let (state, failed) = voice.state(set.words);
        let ink = if failed { set.theme.danger } else { set.theme.muted };
        let state = set.text(state, Theme::text(Face::Text, TEXT_META, ink), wide);
        let said = (!voice.said.is_empty())
            .then(|| set.text(&*voice.said, Theme::text(Face::Text, TEXT_BODY, set.theme.foreground), wide));
        let tall = 6.0 + state.size().y + said.as_ref().map_or(0.0, |said| 2.0 + last(said));
        Self { state, said, failed, tall }
    }

    pub fn draw(self, ui: &Ui, at: Pos2) {
        let place = Rect::from_min_size(at, self.state.size());
        let read = |place: Rect, name: &str, galley: &Galley, live| {
            let told = ui.interact(place, Id::unique(name), Sense::hover());
            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
            ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(live));
        };
        read(place, "how it is heard", &self.state, if self.failed { Told::Assertive } else { Told::Polite });
        let under = place.left_bottom() + vec2(0.0, 2.0);
        ui.painter().galley(place.min, self.state, egui::Color32::PLACEHOLDER);
        if let Some(said) = self.said {
            let (tall, all) = (last(&said), said.size());
            let place = Rect::from_min_size(under, vec2(all.x, tall));
            read(place, "what is heard", &said, Told::Polite);
            let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place.expand2(vec2(1.0, 0.0))));
            painter.galley(under - vec2(0.0, all.y - tall), said, egui::Color32::PLACEHOLDER);
        }
    }
}

/// How tall the last two lines are.
fn last(said: &Galley) -> f32 {
    said.rows.iter().rev().take(2).map(|row| row.size.y).sum()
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
            Stage::Speaking if self.said.is_empty() => LISTENS,
            Stage::Speaking => LIVE,
            Stage::Writing if self.note => RECORDS,
            Stage::Writing => WRITES,
            Stage::Failed(Why::Core(reason)) => return (reason.clone(), true),
            Stage::Failed(Why::Microphone(trouble)) => trouble.text(),
            Stage::Failed(Why::Setup) => SETUP,
            Stage::Failed(Why::Silence) => SILENCE,
        };
        (words.say(text).into(), !self.is_busy())
    }

    /// The pill under the box, or over what is above it when there is no room.
    pub fn show(&mut self, ui: &Ui, view: &View, (rect, top): (Rect, f32), orders: &mut Vec<Order>) {
        let under = rect.bottom() + 8.0;
        let y = if under + TALL < ui.clip_rect().bottom() { under } else { top - 8.0 - TALL };
        self.stand(ui, view, (pos2(rect.right(), y), true), orders);
    }

    /// The pill in the corner of what covers the box. It is all that shows of it there, so it also ends it.
    pub fn over(&mut self, ui: &Ui, view: &View, cover: Rect, orders: &mut Vec<Order>) {
        self.stand(ui, view, (cover.right_bottom() - vec2(INSET, INSET + TALL), false), orders);
    }

    /// Draws the pill on the left of this point, beside its box or without it.
    fn stand(&mut self, ui: &Ui, view: &View, (right, has_box): (Pos2, bool), orders: &mut Vec<Order>) {
        self.drawn = ui.ctx().cumulative_pass_nr();
        let speaks = self.stage == Stage::Speaking;
        let holds = self.is_busy() || self.keeps();
        let does = match &self.stage {
            Stage::Failed(Why::Setup) => Some((icon::SLIDERS, Page::Voice.name(), Order::Setting(Page::Voice, None))),
            Stage::Speaking if !has_box => {
                Some((icon::CHECK, if self.note { ATTACHES } else { FINISH }, Order::Voice(Wish::Finish)))
            }
            _ if self.keeps() => {
                Some((icon::AGAIN, if self.note { texts::RETRY } else { AGAIN }, Order::Voice(Wish::Again)))
            }
            _ => None,
        };
        let parts = [(speaks, 7.0 + GAP), (holds, CLOCK + GAP), (does.is_some(), SIDE + GAP), (!speaks, GAP)];
        let more: f32 = parts.iter().filter(|(on, _)| *on).map(|(_, wide)| wide).sum();
        let size = vec2(GAP + SIDE + 2.0 * GAP + WAVE.x + 2.0 * GAP + more, TALL);
        let place = Rect::from_min_size(right - vec2(size.x, 0.0), size);
        let area = Area::new(Id::unique("dictation")).order(egui::Order::Foreground);
        area.fixed_pos(place.min).constrain(false).show(ui.ctx(), |ui| {
            ui.allocate_rect(place, Sense::click());
            crate::web::spare(ui, place);
            let group = self.pill(ui, view.set, place, (holds, does), orders);
            // The box says it when it is there.
            if !has_box && !self.is_busy() {
                group.on_hover_text(self.state(view.set.words).0);
            }
        });
    }

    fn pill(
        &mut self,
        ui: &Ui,
        set: &Setter,
        place: Rect,
        (holds, does): (bool, Option<(char, Text, Order)>),
        orders: &mut Vec<Order>,
    ) -> Response {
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
            Stage::Opening | Stage::Writing => (Moves::Alone, theme.muted),
        };
        let wave = Rect::from_min_size(at + vec2(GAP, -WAVE.y / 2.0), WAVE);
        self.spectrum.show(ui, wave, moves, &self.tape, ink);
        at.x = wave.right() + 2.0 * GAP;
        if holds {
            let (seconds, ink) = (self.tape.seconds(), if speaks { theme.foreground } else { theme.muted });
            let clock = format!("{}:{:02}", seconds / 60, seconds % 60);
            let clock = set.line(clock, Theme::text(Face::Text, TEXT_META, ink), CLOCK);
            ui.painter().galley(at + vec2(CLOCK - clock.size().x, -clock.size().y / 2.0), clock, ink);
            at.x += CLOCK + GAP;
        }
        if let Some((sign, name, order)) = does {
            let center = at + vec2(SIDE / 2.0, 0.0);
            if menu::small(ui, set, mend(), center, sign, words.say(name)).clicked() {
                orders.push(order);
            }
        }
        group
    }
}
