//! What stopped a conversation until its plan is back, above the box, with the ways not to wait.

use crate::{
    app::{Order, View},
    choices, menu,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Time,
    threads::{Thread, ThreadParams},
    turns::{CancelRetry, RecoveryKind, Resume, ResumeParams},
};
use egui::{Rect, Response, StrokeKind, Ui, pos2, vec2};

const LIMIT: Text = Text("Usage limit reached", "Limite d'usage atteinte");
const NO_RETRY: Text = Text("Don't resume", "Ne pas reprendre");
const OTHER_MODEL: Text = Text("Resume with another model", "Reprendre avec un autre modèle");
const TALL: f32 = 76.0;

/// Until when the plan holds a conversation, and whether it goes on by itself then.
fn held(thread: &Thread) -> Option<(Time, bool)> {
    let cut = thread.recovery.as_ref().filter(|cut| cut.kind == RecoveryKind::UsageLimit);
    let retry = thread.retry.as_ref().map(|retry| (retry.resets_at.unwrap_or(retry.at), true));
    retry.or_else(|| Some((cut?.resets_at.flatten()?, false)))
}

/// Draws it on what is below. Says how much room it takes.
pub fn show(ui: &Ui, view: &View, thread: &Thread, below: Rect, orders: &mut Vec<Order>) -> f32 {
    let Some((until, retries)) = held(thread) else {
        return 0.0;
    };
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let place =
        Rect::from_min_max(pos2(below.left(), below.top() - 8.0 - TALL), pos2(below.right(), below.top() - 8.0));
    ui.painter().rect(place, RADIUS_LG, theme.card, Theme::hairline(theme.border), StrokeKind::Inside);
    let mark = set.icon(icon::CLOCK, 16.0, theme.live);
    ui.painter().galley(pos2(place.left() + 14.0, place.top() + 13.0), mark, theme.live);
    let title = set.line(words.say(LIMIT), Theme::text(Face::Title, TEXT_BODY, theme.foreground), f32::INFINITY);
    ui.painter().galley(pos2(place.left() + 39.0, place.top() + 10.5), title, theme.foreground);
    let about = if retries { words.goes_on(until) } else { words.is_back(until) };
    let about = set.line(about, Theme::text(Face::Text, TEXT_META, theme.subtle), place.width() - 53.0);
    ui.painter().galley(pos2(place.left() + 39.0, place.bottom() - 35.0), about, theme.subtle);
    // It says in how long.
    ui.ctx().request_repaint_after_secs(((until.0 - Time::now().0).rem_euclid(60_000) + 1) as f32 / 1000.0);

    let mut right = pos2(place.right() - 12.0, place.top() + 24.0);
    if let Some(turn_id) =
        thread.recovery.as_ref().map(|cut| cut.turn_id).or(thread.retry.as_ref().map(|retry| retry.turn_id))
    {
        let current = choices::model(view.store, &choices::of(thread)).map(|model| &model.id);
        let models = view.store.provider(&thread.provider_id).map_or(&[][..], |provider| &provider.models);
        let others: Vec<_> = models.iter().filter(|model| !model.legacy && Some(&model.id) != current).collect();
        if !others.is_empty() {
            menu::under(&button(ui, view, &mut right, words.say(OTHER_MODEL), Look::Primary), |ui| {
                for model in others {
                    if menu::item(ui, set, icon::ARROW_RIGHT, &model.name) {
                        let (thread_id, model) = (thread.id, Some(Some(model.id.clone())));
                        let resume =
                            ResumeParams { thread_id, turn_id, model, effort: None, expected_selection_version: None };
                        orders.push(Order::tell::<Resume>(resume));
                    }
                }
            });
        }
    }
    if thread.retry.is_some() && button(ui, view, &mut right, words.say(NO_RETRY), Look::Outline).clicked() {
        orders.push(Order::tell::<CancelRetry>(ThreadParams { thread_id: thread.id }));
    }
    TALL + 8.0
}

fn button(ui: &Ui, view: &View, right: &mut egui::Pos2, name: &str, look: Look) -> Response {
    let theme = view.set.theme;
    let ink = if look == Look::Primary { theme.accent_ink } else { theme.foreground };
    let said = view.set.line(name, Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let size = vec2(said.size().x + 24.0, 28.0);
    let place = Rect::from_min_size(pos2(right.x - size.x, right.y - 14.0), size);
    let pressed = press(ui, ui.scope_id().with(name), place, name, look, theme);
    ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
    right.x = place.left() - 8.0;
    pressed
}
