//! Whether a person can speak here instead of typing, and the way to it, in the tour.

use super::{Welcome, detail, steps::row};
use crate::{
    app::Order,
    ask::Ask,
    facts::Fact,
    form::{button, button_wide},
    pages::{
        policy,
        voice::{Configure, Configured},
    },
    sheet::Look,
    store::News,
    texts::Text,
    theme::{Face, TEXT_META, Theme},
};
use api::{
    Empty, Method,
    policy::Rule,
    speech::{Engine, Install, InstallCancel, InstallParams, Read, ReadConfig, Status},
};
use egui::{Rect, vec2};
use std::time::Duration;

const GET: Text = Text("Install local dictation", "Installer la dictée locale");
const WEIGHS: Text =
    Text("About 200 MB. Audio stays on this computer.", "Environ 200\u{a0}Mo. Le son reste sur cet ordinateur.");
const COMES: Text = Text("Downloading voice engine", "Téléchargement du moteur vocal");
const GIVE_UP: Text = Text("Cancel download", "Annuler le téléchargement");
const CAN: Text = Text(
    "Dictation is ready. Use the microphone in the composer.",
    "La dictée est prête. Utilisez le micro du champ de message.",
);
const THERE: Text = Text("All of this is in Settings.", "Tout ça se retrouve dans les réglages.");
const READS: Text = Text("Reading the voice engine", "Lecture du moteur vocal");

/// How often the core is asked, while a model is on its way: no event says it.
const EACH: f64 = 1.0;

/// What the core answers is how its voice is now.
fn asks<M: Method<Params: Clone + Sync, Answer = Status>>(params: M::Params) -> Order {
    Order::Ask(Ask::of::<M>(params, |answer| News::Learned(Fact::of::<Read>(answer))))
}

pub fn show(tour: &mut Welcome, form: &mut crate::form::Form) {
    let (set, store) = (form.view.set, form.view.store);
    let (theme, words) = (set.theme, set.words);
    let status = store.facts.of::<Read>();
    let config = store.facts.known::<ReadConfig>();
    if tour.gets && config.is_some_and(|config| config.engine == Engine::Local) {
        form.orders.push(asks::<Install>(InstallParams { model: None, url: None }));
    }
    tour.gets &= !matches!(status, Some(Err(_))) && config.is_none_or(|config| config.engine != Engine::Local);
    let runs = tour.gets || matches!(status, Some(Ok(status)) if status.models.installing);
    let now = form.ui.input(|input| input.time);
    if (status.is_none() || runs) && (tour.asked == 0.0 || now >= tour.asked + EACH) {
        tour.asked = now;
        form.orders.push(Order::learn::<Read>(Empty {}));
        form.orders.push(Order::learn::<ReadConfig>(Empty {}));
    }
    if runs {
        form.ui.request_repaint_after(Duration::from_secs_f64((tour.asked + EACH - now).max(0.05)));
    }
    match status {
        None => detail(form, words.say(READS)),
        Some(Err(reason)) => refused(form, reason),
        Some(Ok(status)) if status.ready => detail(form, words.say(CAN)),
        Some(Ok(status)) if status.models.installing => {
            detail(form, words.say(COMES));
            form.ui.add_space(6.0);
            let line = row(form, 34.0);
            let wide = button_wide(set, words.say(GIVE_UP));
            let bar = Rect::from_min_size(line.left_center() - vec2(0.0, 3.0), vec2(line.width() - wide - 12.0, 6.0));
            form.ui.painter().rect_filled(bar, 3, theme.surface_3);
            let share = status.models.downloaded_bytes as f32 / status.models.total_bytes.max(1) as f32;
            let come = bar.with_max_x(bar.left() + bar.width() * share.clamp(0.0, 1.0));
            form.ui.painter().rect_filled(come, 3, theme.foreground);
            let place = line.with_min_x(line.right() - wide);
            if button(form.ui, set, place, ("voice", words.say(GIVE_UP)), Look::Bare) {
                form.orders.push(asks::<InstallCancel>(Empty {}));
            }
        }
        Some(Ok(status)) if status.models.can_install_runtime => {
            detail(form, words.say(WEIGHS));
            form.ui.add_space(6.0);
            let line = row(form, 34.0);
            let place = line.with_max_x(line.left() + button_wide(set, words.say(GET)));
            let refused = policy::forbids(store, Rule::Dictation);
            let pressed = form.ui.add_enabled_ui(!refused && config.is_some(), |ui| {
                button(ui, set, place, ("voice", words.say(GET)), Look::Outline)
            });
            if let Some(config) = config.filter(|_| pressed.inner) {
                // What is on its way is the model of the engine in use: that one is chosen first.
                tour.gets = true;
                tour.asked = now;
                if config.engine != Engine::Local {
                    form.orders.push(asks::<Configure>(Configured::local(config)));
                }
            }
        }
        Some(Ok(_)) => detail(form, words.say(THERE)),
    }
    if let Some(Ok(Status { error: Some(reason), .. })) = status {
        refused(form, reason);
    }
}

fn refused(form: &mut crate::form::Form, reason: &str) {
    let (set, ink) = (form.view.set, form.view.set.theme.danger);
    let said = set.text(reason, Theme::text(Face::Text, TEXT_META, ink), form.ui.available_width());
    let place = row(form, said.size().y + 6.0);
    form.read(place.min, said, ink);
}
