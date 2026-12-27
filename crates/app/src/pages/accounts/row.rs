//! The line of an agent: its mark, how it stands and its next step. Two versions of one agent share a line.

use super::{
    Hand, SIGN_IN, body, lead,
    setup::{self, Step},
    signing,
};
use crate::{
    app::Order,
    form::{self, Form},
    logo, pages,
    popover::tag,
    sheet::{Look, press},
    texts::{ACCOUNTS, FAILED, TURNED_OFF, Text},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
    tip,
};
use api::{
    accounts::AccountStatus,
    installs::InstallState,
    providers::{self, Provider, SignsIn},
};
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, StrokeKind, epaint::RectShape, pos2, vec2};

const OFF_BY_RULE: Text = Text("Turned off by your organization", "Désactivé par votre organisation");
pub const USE: Text = Text("Use {}", "Utiliser {}");
const SET_UP: Text = Text("Set up", "Configurer");
const SET_UP_DOUANE: Text = Text("Set up Douane", "Configurer Douane");
const THROUGH_DOUANE: Text = Text(
    "{} has no sign-in of its own: every request goes through Douane, which serves it the DeepSeek models of your subscriptions.",
    "{} n'a pas de connexion à lui\u{a0}: chaque requête passe par Douane, qui lui sert les modèles DeepSeek de vos abonnements.",
);
const VIA: Text = Text("through {}", "via {}");
const DETAILS: Text = Text("Details: {}", "Détails\u{a0}: {}");
const ABSENT: Text = Text("Not installed · {}", "Pas installé, {}");
const DOWNLOADING: Text = Text("Downloading · {}", "Téléchargement, {}");
const VERIFYING: Text = Text("Checking the download", "Vérification de l'archive");
const EXTRACTING: Text = Text("Unpacking", "Décompression");
const FREE: Text = Text("free models", "modèles gratuits");
const EXPERIMENTAL: Text = Text("Experimental", "Expérimental");
const OBSOLETE: Text = Text("Obsolete", "Obsolète");
const REPLACED: Text = Text("Replaced by {}", "Remplacé par {}");

pub fn show(form: &mut Form, hand: &mut Hand, row: &[&Provider], (first, last): (bool, bool)) {
    let theme = form.view.set.theme;
    let agent = lead(form.view.store, hand, row);
    let open = hand.open.contains(&row[0].id);
    let ground = form.ui.painter().add(Shape::Noop);
    let before = form.ui.cursor().min;
    let top = head(form, hand, row, agent);
    for member in row {
        signing::show(form, hand, member);
    }
    if !open {
        return;
    }
    // The way in that works comes first.
    let others = row.iter().copied().filter(|one| one.id != agent.id);
    for member in [agent].into_iter().chain(others) {
        form.part(("member", &member.id), true, |form| {
            if row.len() > 1 {
                name(form, hand, member);
            }
            body::show(form, hand, member);
        });
    }
    form.more(8.0);
    let corners = |on: bool| if on { RADIUS_LG } else { 0 };
    let corners = CornerRadius { nw: corners(first), ne: corners(first), sw: corners(last), se: corners(last) };
    let place = Rect::from_min_max(before, pos2(top.right() + 20.0, form.ui.cursor().top())).shrink(1.0);
    let edge = Theme::hairline(Color32::TRANSPARENT);
    form.ui.painter().set(ground, RectShape::new(place, corners, theme.surface_2, edge, StrokeKind::Inside));
}

/// The line itself: its mark, its name, what it needs or how it stands, and its next step.
fn head(form: &mut Form, hand: &mut Hand, row: &[&Provider], agent: &Provider) -> Rect {
    let (set, theme, words, store) = (form.view.set, form.view.set.theme, form.view.set.words, form.view.store);
    let (step, open, alone) = (Step::of(store, hand, agent), hand.open.contains(&row[0].id), row.len() == 1);
    let (off, ready) = (!agent.enabled, step == Step::Ready);
    let gateway = setup::through(store, agent);
    let busy = matches!(step, Step::Installing | Step::SigningIn);
    let asks = !off && !open && !ready && !busy;
    let rect = form.room(if asks { 74.0 } else { 70.0 });
    let middle = rect.center().y;
    let mut right = rect.right();
    let mut turns = false;

    if off && alone {
        let place = pos2(right - 24.0, middle);
        turn(form, agent, place);
        right -= 64.0;
    } else if !off && step == Step::Gateway {
        let does = words.say(SET_UP_DOUANE);
        let pressed = form.end(&mut right, middle, (None, does), Look::Primary);
        if pressed.on_hover_text(words.fill(THROUGH_DOUANE, &agent.name)).clicked() {
            form.orders.push(Order::Setting(pages::Page::Limits, Some("subscriptionProxy.enabled")));
        }
    } else if asks || (!off && !open && setup::is_free(store, agent) && agent.login != SignsIn::default()) {
        let only_install = agent.sign_in_optional == Some(true) || agent.login == SignsIn::default();
        let sets_up = gateway.is_some()
            || matches!(step, Step::Manual | Step::Repair | Step::Installing)
            || (step == Step::Install && only_install);
        let look = if ready { Look::Outline } else { Look::Primary };
        let does = words.say(if sets_up { SET_UP } else { SIGN_IN });
        turns = form.end(&mut right, middle, (None, does), look).clicked();
    }
    if open || off || ready {
        right -= 17.0;
        let chevron = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 16.0, theme.muted);
        form.ui.painter().galley(pos2(right, middle - chevron.size().y / 2.0), chevron, theme.muted);
        right -= 8.0;
    }
    if !asks {
        let said = state(form, agent, step);
        let ink = if ready && !off { theme.success } else { theme.muted };
        form.end_words(&mut right, middle, ((ready && !off).then_some(icon::CHECK), &said), ink);
    }

    let place = Rect::from_min_max(rect.left_top() + vec2(-8.0, 8.0), pos2(right, rect.bottom() - 8.0));
    let called = words.fill(DETAILS, &row[0].name);
    let pressed = press(form.ui, form.ui.scope_id().with("details"), place, &called, Look::Bare, theme);
    form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
    let ink = if off { theme.subtle } else { theme.foreground };
    logo::show(form.ui, set, &row[0].id, &row[0].name, rect.left_center() + vec2(13.5, 0.0), 27.0);
    let left = rect.left() + 40.0;
    let title = set.line(&row[0].name, Theme::text(Face::Title, if open { 20.0 } else { 16.0 }, ink), right - left);
    let under = asks.then(|| match &gateway {
        Some((name, _)) => words.fill(VIA, name),
        None => setup::needs(&agent.id).map_or_else(|| state(form, agent, step), |needs| words.say(needs).into()),
    });
    let under = under.map(|text| set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), right - left));
    let tall = title.size().y + under.as_ref().map_or(0.0, |under| under.size().y + 2.0);
    let at = pos2(left, middle - tall / 2.0);
    let (after, below) = (left + title.size().x, title.size().y + 2.0);
    form.read(at, title, ink);
    if let Some(under) = under {
        form.read(at + vec2(0.0, below), under, theme.muted);
    }
    if alone {
        badges(form, agent, pos2(after + 10.0, at.y + below / 2.0));
    }
    if (pressed.clicked() || turns) && !hand.open.remove(&row[0].id) {
        hand.open.insert(row[0].id.clone());
    }
    rect
}

fn badges(form: &Form, agent: &Provider, mut at: Pos2) {
    let (set, words) = (form.view.set, form.view.set.words);
    for (is, text) in [(agent.experimental, EXPERIMENTAL), (agent.deprecated.is_some(), OBSOLETE)] {
        if is {
            at.x = tag(form.ui, set, at, words.say(text), set.theme.muted) + 8.0;
        }
    }
    if let Some(by) = agent.deprecated.as_ref().and_then(|old| old.replaced_by.as_ref()) {
        let by = form.view.store.provider(by).map_or(&**by, |agent| &agent.name);
        tip::show(form.ui, set, at - vec2(8.0, 0.0), &agent.name, &[("", &words.fill(REPLACED, by))]);
    }
}

pub fn turn(form: &mut Form, agent: &Provider, place: Pos2) {
    let name = form.view.set.words.fill(USE, &agent.name);
    let may = agent.policy.is_none();
    let mut asked = false;
    form.ui.add_enabled_ui(may, |ui| {
        asked = form::switch(ui, form.view.set, place, &name, agent.enabled);
    });
    if asked && may {
        let params = providers::SetEnabledParams { provider_id: agent.id.clone(), enabled: !agent.enabled };
        form.orders.push(Order::tell::<providers::SetEnabled>(params));
    }
}

/// How an agent stands, never what to do about it.
pub fn state(form: &Form, agent: &Provider, step: Step) -> String {
    let (words, store) = (form.view.set.words, form.view.store);
    let plain = || words.say(step.name()).to_string();
    match (step, &agent.install) {
        _ if agent.policy.is_some() => words.say(OFF_BY_RULE).into(),
        _ if !agent.enabled => words.say(TURNED_OFF).into(),
        (_, Some(InstallState::Downloading { received_bytes, total_bytes, .. })) => {
            let share = *received_bytes as f64 / (*total_bytes).max(1) as f64 * 100.0;
            words.fill(DOWNLOADING, words.either(format!("{share:.0}%"), format!("{share:.0}\u{a0}%")))
        }
        (_, Some(InstallState::Verifying { .. })) => words.say(VERIFYING).into(),
        (_, Some(InstallState::Extracting { .. })) => words.say(EXTRACTING).into(),
        (Step::Install, Some(InstallState::Failed { .. })) => words.say(FAILED).into(),
        (Step::Install, Some(InstallState::Absent { archive_bytes, .. })) => {
            words.fill(ABSENT, words.weight(*archive_bytes))
        }
        (Step::Ready, _) => {
            let more = if let Some((name, _)) = setup::through(store, agent) {
                words.fill(VIA, name)
            } else if setup::is_free(store, agent) {
                words.say(FREE).into()
            } else {
                let count = setup::own(store, agent).filter(|one| one.status == AccountStatus::Ok).count();
                if count < 2 {
                    return plain();
                }
                words.fill(ACCOUNTS, count)
            };
            format!("{} · {more}", plain())
        }
        _ => plain(),
    }
}

/// One of the agents that share a line.
fn name(form: &mut Form, hand: &Hand, agent: &Provider) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let rect = form.room(52.0);
    let middle = rect.center().y;
    logo::show(form.ui, set, &agent.id, &agent.name, pos2(rect.left() + 8.0, middle), 16.0);
    let title = set.line(&agent.name, Theme::text(Face::Title, TEXT_META, theme.foreground), 300.0);
    let after = rect.left() + 26.0 + title.size().x;
    form.read(pos2(rect.left() + 26.0, middle - title.size().y / 2.0), title, theme.foreground);
    badges(form, agent, pos2(after + 10.0, middle));
    let mut right = rect.right();
    if !agent.enabled {
        turn(form, agent, pos2(right - 24.0, middle));
        right -= 64.0;
    }
    let step = Step::of(form.view.store, hand, agent);
    let said = state(form, agent, step);
    form.end_words(&mut right, middle, (None, &said), theme.muted);
}
