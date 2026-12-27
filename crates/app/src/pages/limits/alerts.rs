//! The alerts of an account: for its five hours and for its week, the shares left that each send a notification.

use super::{Hand, told};
use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form},
    sheet::{Look, press},
    texts::{SOME_LEFT, Text},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, Theme, icon},
    tip,
};
use api::accounts::{Period, Quota, SetAlert, SetAlertParams, Window};
use egui::{Id, Rect, Shape, StrokeKind, Vec2, epaint::RectShape, pos2, vec2};
use std::collections::BTreeSet;

const ALERTS: Text = Text("Alerts", "Alertes");
const HINT: Text = Text(
    "A notification each time a window falls to a share left you picked, once per window. Pick several, or add your own. The limits are read every five minutes while an alert is set.",
    "Une notification chaque fois qu'une fenêtre descend à une part restante choisie, une fois par fenêtre. Choisissez-en plusieurs ou ajoutez la vôtre. Les limites sont relues toutes les cinq minutes tant qu'une alerte est réglée.",
);
const LEFT: Text = Text("% left", "% restant");
const AT: Text = Text("{}%", "{}\u{a0}%");
const CUSTOM: Text = Text("Custom", "Autre");
const CUSTOM_LABEL: Text = Text("Custom share left, 0 to 99", "Part restante personnalisée, de 0 à 99");
const REMOVE: Text = Text("Remove {}%", "Retirer {}\u{a0}%");
/// Those that are offered, whichever are on.
const OFFERED: [u8; 3] = [50, 25, 10];
/// How many the core keeps for one period.
const MOST: usize = 6;
const CHIP: f32 = 28.0;

fn called(period: Period) -> Text {
    match period {
        Period::FiveHour => Text("5 hours", "5 heures"),
        Period::Weekly => Text("Weekly", "Semaine"),
    }
}

/// The period that a window is of, when it is one that a person can be told of.
fn period(window: &Window) -> Option<Period> {
    let text = format!("{} {}", window.id, window.label).to_lowercase();
    let says = |all: &[&str]| all.iter().any(|one| text.contains(one));
    if says(&["week", "seven", "7d", "7 d", "7-d", "604800s"]) {
        Some(Period::Weekly)
    } else {
        says(&["five", "5h", "5 h", "5-h", "rolling", "18000s"]).then_some(Period::FiveHour)
    }
}

/// Those of an account: the ones it has a window of, and the ones already set.
fn periods(quota: &Quota) -> impl Iterator<Item = Period> {
    let has = |period| {
        chosen(quota, period).is_some()
            || quota.limits.windows.iter().any(|window| self::period(window) == Some(period))
    };
    [Period::FiveHour, Period::Weekly].into_iter().filter(move |period| has(*period))
}

fn chosen(quota: &Quota, period: Period) -> Option<&Vec<u8>> {
    quota.alerts.as_ref()?.get(&period)
}

pub fn has(quota: &Quota) -> bool {
    periods(quota).next().is_some()
}

/// Opens them, and says which are on.
pub fn bell(form: &mut Form, hand: &mut Hand, quota: &Quota, center: egui::Pos2) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let on: Vec<_> = periods(quota)
        .filter_map(|period| Some((period, chosen(quota, period).filter(|all| !all.is_empty())?)))
        .map(|(period, shares)| {
            let shares: Vec<_> = shares.iter().map(|share| words.fill(AT, share)).collect();
            format!("{}: {}", words.say(called(period)), words.fill(SOME_LEFT, shares.join(", ")))
        })
        .collect();
    let mut name = words.say(ALERTS).to_string();
    if !on.is_empty() {
        name = format!("{name}: {}", on.join(", "));
    }
    let open = hand.alerts.contains(&quota.account_id);
    let place = Rect::from_center_size(center, Vec2::splat(28.0));
    if open {
        form.ui.painter().rect_filled(place, RADIUS_MD, theme.active);
    }
    let pressed = press(form.ui, Id::unique(("bell", &quota.account_id)), place, &name, Look::Bare, theme);
    form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    let (sign, ink) = if on.is_empty() { (icon::BELL, theme.muted) } else { (icon::BELL_RING, theme.accent_text) };
    let sign = set.icon(sign, 16.0, ink);
    form.ui.painter().galley(center - sign.size() / 2.0, sign, ink);
    if pressed.on_hover_text(name).clicked() {
        hand.alerts.retain(|one| *one != quota.account_id);
        if !open {
            hand.alerts.push(quota.account_id.clone());
        }
    }
}

pub fn show(form: &mut Form, hand: &mut Hand, quota: &Quota) {
    if !hand.alerts.contains(&quota.account_id) {
        return;
    }
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let ground = form.ui.painter().add(Shape::Noop);
    let head = form.more(34.0);
    let title = set.line(words.say(ALERTS), Theme::text(Face::Medium, TEXT_META, theme.muted), 200.0);
    let unit = set.line(words.say(LEFT), Theme::text(Face::Text, TEXT_META, theme.subtle), 100.0);
    let at = pos2(head.left() + 12.0, head.center().y - title.size().y / 2.0 + 3.0);
    let after = at.x + title.size().x + 6.0;
    form.ui.painter().galley(pos2(after, at.y), unit.clone(), theme.subtle);
    form.read(at, title, theme.muted);
    tip::show(
        form.ui,
        set,
        pos2(after + unit.size().x, head.center().y + 3.0),
        words.say(ALERTS),
        &[("", words.say(HINT))],
    );
    for period in periods(quota) {
        form.part(("alerts", called(period).0), true, |form| shares(form, hand, quota, period));
    }
    form.more(6.0);
    let place = Rect::from_min_max(head.min, pos2(head.right(), form.ui.cursor().top()));
    let edge = Theme::hairline(egui::Color32::TRANSPARENT);
    form.ui.painter().set(ground, RectShape::new(place, RADIUS_LG, theme.surface_3, edge, StrokeKind::Inside));
    form.ui.add_space(14.0);
}

/// The shares of one period: those that are offered and those of one's own, each on or off, on as many lines as needed.
fn shares(form: &mut Form, hand: &mut Hand, quota: &Quota, period: Period) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let of = (quota.account_id.clone(), period);
    // A second press may come before the answer to the first.
    let sent = hand.sent.get(&of).filter(|(mark, _)| form.view.store.facts.taken(*mark).is_none());
    let on = sent.map(|(_, all)| all.clone()).or_else(|| chosen(quota, period).cloned()).unwrap_or_default();
    let all: BTreeSet<u8> = OFFERED.into_iter().chain(on.iter().copied()).collect();
    let writes = hand.writes.as_ref().is_some_and(|(account, of)| *account == quota.account_id && *of == period);
    let name = set.line(words.say(called(period)), Theme::text(Face::Text, TEXT_META, theme.foreground), 90.0);
    let mut line = form.more(CHIP + 6.0).shrink2(vec2(12.0, 0.0));
    let from = line.left() + 78.0;
    form.read(pos2(line.left(), line.top() + (CHIP - name.size().y) / 2.0), name, theme.foreground);
    let mut left = from;
    let mut change: Option<Vec<u8>> = None;
    let place = |form: &mut Form, left: &mut f32, line: &mut Rect, wide: f32| {
        if *left + wide > line.right() {
            *line = form.more(CHIP + 6.0).shrink2(vec2(12.0, 0.0));
            *left = from;
        }
        let place = Rect::from_min_size(pos2(*left, line.top()), vec2(wide, CHIP));
        *left = place.right() + 4.0;
        place
    };
    for share in all.into_iter().rev() {
        let is_on = on.contains(&share);
        let ink = if is_on { theme.background } else { theme.muted };
        let said = set.line(words.fill(AT, share), Theme::text(Face::Text, TEXT_META, ink), 80.0);
        let rect = place(form, &mut left, &mut line, (said.size().x + 18.0).max(44.0));
        if chip(form, rect, (&words.fill(AT, share), said), is_on, !OFFERED.contains(&share)) {
            let others = on.iter().copied().filter(|one| *one != share);
            change = Some(others.chain((!is_on).then_some(share)).collect());
        }
    }
    if writes {
        let rect = place(form, &mut left, &mut line, 72.0);
        let field = Field { hint: "0-99", ..Field::default() };
        let written = form.write(rect, words.say(CUSTOM_LABEL), "", field);
        let share = written.as_ref().and_then(|text| text.trim().parse::<u8>().ok());
        if let Some(share) = share.filter(|share| *share < 100 && !on.contains(share)) {
            change = Some(on.iter().copied().chain([share]).collect());
        }
        let is_over = form.held(words.say(CUSTOM_LABEL)).is_none() && !form.has(words.say(CUSTOM_LABEL));
        if written.is_some() || is_over {
            hand.writes = None;
        }
    } else if on.len() < MOST {
        let said = set.line(words.say(CUSTOM), Theme::text(Face::Text, TEXT_META, theme.muted), 80.0);
        let rect = place(form, &mut left, &mut line, said.size().x + 34.0);
        let pressed = press(form.ui, form.ui.scope_id().with("custom"), rect, words.say(CUSTOM), Look::Outline, theme);
        let plus = set.icon(icon::PLUS, 13.0, theme.muted);
        form.ui.painter().galley(rect.left_center() + vec2(9.0, -plus.size().y / 2.0), plus, theme.muted);
        form.ui.painter().galley(rect.left_center() + vec2(25.0, -said.size().y / 2.0), said, theme.muted);
        if pressed.clicked() {
            hand.writes = Some((quota.account_id.clone(), period));
            form.take(words.say(CUSTOM_LABEL));
        }
    }
    if let Some(thresholds) = change {
        let params = SetAlertParams { account_id: quota.account_id.clone(), period, thresholds };
        let mark = Mark::next();
        hand.sent.insert(of, (mark, params.thresholds.clone()));
        form.orders.push(Order::hands::<SetAlert>(mark, params, told));
    }
}

fn chip(form: &mut Form, place: Rect, (name, said): (&str, std::sync::Arc<egui::Galley>), on: bool, own: bool) -> bool {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let pressed = press(form.ui, form.ui.scope_id().with(("share", name)), place, name, Look::Outline, theme);
    if on {
        form.ui.painter().rect_filled(place, RADIUS_MD, theme.foreground);
    }
    form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_toggled(on.into()));
    form.ui.painter().galley(place.center() - said.size() / 2.0, said, theme.muted);
    let share = name.trim_end_matches(['%', '\u{a0}']);
    let pressed = if own { pressed.on_hover_text(words.fill(REMOVE, share)) } else { pressed };
    pressed.clicked()
}
