//! What was spent over a period: in all, by agent and by day, then by conversation, by project and by model.

mod chart;
mod lists;
mod said;
pub mod sums;

pub(super) use lists::{BREAKDOWN, THREADS};

use crate::{
    app::Order,
    form::{self, Form},
    logo,
    popover::tag,
    sheet::{Look, icon_button},
    texts::{ALL_PROJECTS, PROJECT, PROVIDER, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    ProjectId,
    usage::{History, HistoryParams, Past},
};
use egui::{Id, Rect, Sense, Vec2, pos2, vec2};
use std::sync::Arc;
use sums::{Sum, Summary};

const REFRESH: Text = Text("Refresh usage", "Actualiser la consommation");
const RANGE: Text = Text("Range", "Période");
const DAYS: Text = Text("{} days", "{} jours");
const MEASURE: Text = Text("Measure", "Mesure");
const ALL_PROVIDERS: Text = Text("All providers", "Tous les fournisseurs");
const EMPTY: Text = Text("No turn finished in the last {} days.", "Aucun tour terminé sur les {} derniers jours.");
const PARTIAL: Text = Text("Partial", "Partiel");
const NO_INVOICE: Text = Text("Not an invoice", "Pas une facture");
const NOTE: Text = Text(
    "Costs are the tokens at each model's public API rates, from models.dev. A model with no listed rate uses the cost its agent reported. On a subscription this is not an invoice.",
    "Les coûts sont les jetons au tarif API public de chaque modèle, d'après models.dev. Un modèle sans tarif connu prend le coût rapporté par son agent. Sur un abonnement, ce n'est pas une facture.",
);
const UNPRICED: Text = Text(
    "No price for {}: no public rate and no reported cost.",
    "Aucun prix pour {}\u{a0}: ni tarif public, ni coût rapporté.",
);
const TEXT_TOTAL: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    #[default]
    Tokens,
    Cost,
    Turns,
}

impl Measure {
    const ALL: [Self; 3] = [Self::Tokens, Self::Cost, Self::Turns];

    const fn name(self) -> Text {
        match self {
            Self::Tokens => Text("Tokens", "Jetons"),
            Self::Cost => Text("API estimate", "Estimation API"),
            Self::Turns => Text("Turns", "Tours"),
        }
    }

    const fn total(self) -> Text {
        match self {
            Self::Tokens => Text("Tokens, last {} days", "Jetons, {} derniers jours"),
            Self::Cost => Text("API-rate estimate, last {} days", "Estimation au tarif API, {} derniers jours"),
            Self::Turns => Text("Turns, last {} days", "Tours, {} derniers jours"),
        }
    }
}

/// What a person chose to see, and what was last asked for it.
#[derive(Clone)]
struct Hand {
    days: u16,
    measure: Measure,
    provider: Option<String>,
    /// One project, or none of them for what belongs to no project.
    project: Option<Option<ProjectId>>,
    by_day: bool,
    /// All the projects are listed.
    unfolded: bool,
    /// How many turns had ended when it was asked.
    turns: u64,
    asked: bool,
    /// What the last answer adds up to, by how many had come and the measure.
    made: Option<((u64, Measure), Arc<Summary>)>,
}

impl Default for Hand {
    fn default() -> Self {
        Self {
            days: 30,
            measure: Measure::Tokens,
            provider: None,
            project: None,
            by_day: false,
            unfolded: false,
            turns: 0,
            asked: false,
            made: None,
        }
    }
}

impl Hand {
    fn ask(&mut self, form: &mut Form) {
        (self.asked, self.turns) = (true, form.view.store.turns);
        form.orders.push(Order::learn::<History>(HistoryParams {
            edges: sums::edges(self.days),
            provider_id: self.provider.clone(),
            project_id: self.project,
        }));
    }

    fn summary(&mut self, past: &Past, came: u64) -> Arc<Summary> {
        let key = (came, self.measure);
        if let Some((_, made)) = self.made.as_ref().filter(|(of, _)| *of == key) {
            return made.clone();
        }
        let made = Arc::new(Summary::of(past, self.measure));
        self.made = Some((key, made.clone()));
        made
    }
}

pub fn show(form: &mut Form) {
    let id = Id::unique("usage page");
    let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
    let answer = form.view.store.facts.of::<History>();
    let is_new = answer.is_none() && !std::mem::take(&mut hand.asked);
    if is_new || (answer.is_some() && hand.turns != form.view.store.turns) {
        hand.ask(form);
    } else if answer.is_none() {
        hand.asked = true;
    }
    if filters(form, &mut hand, answer.and_then(Result::ok)) {
        hand.ask(form);
    }
    match answer {
        None => form.card("", |form| form.wait()),
        Some(Err(reason)) => {
            let reason = reason.to_string();
            form.card("", |form| form.note(&reason, form.view.set.theme.danger));
        }
        Some(Ok(past)) => {
            let summary = hand.summary(past, form.view.store.facts.came);
            form.card("", |form| overview(form, &hand, &summary));
            if summary.total.turns > 0 && lists::show(form, &mut hand, past, &summary) {
                hand.ask(form);
            }
        }
    }
    form::keep(form.ui.ctx(), form.view.store, id, hand);
}

/// What of all that was spent shows. Says whether the core has to be asked for it.
fn filters(form: &mut Form, hand: &mut Hand, past: Option<&Past>) -> bool {
    let (words, store) = (form.view.set.words, form.view.store);
    let end = pos2(form.ui.cursor().left() + form.ui.available_width() - 16.0, form.ui.cursor().top() + 18.0);
    let mut asks = icon_button(form.ui, form.view.set, end, icon::REFRESH, 15.0, words.say(REFRESH), true);
    form.row(|form| {
        let ranges = [7, 30, 90].map(|days| (days, words.fill(DAYS, days)));
        if let Some(days) = form.tabs(words.say(RANGE), &ranges, hand.days) {
            (hand.days, asks) = (days, true);
        }
        let measures = Measure::ALL.map(|one| (one, words.say(one.name()).to_string()));
        if let Some(measure) = form.tabs(words.say(MEASURE), &measures, hand.measure) {
            hand.measure = measure;
        }
        let projects = past.map(|past| &*past.projects).unwrap_or_default();
        if projects.len() > 1 || hand.project.is_some() {
            let mut all = vec![(None, words.say(ALL_PROJECTS).to_string())];
            all.extend(projects.iter().map(|one| (Some(one.project_id), lists::project(form, one))));
            if let Some(project) = form.among(words.say(PROJECT), &all, hand.project) {
                (hand.project, asks) = (project, true);
            }
        }
        let mut all = vec![(None, words.say(ALL_PROVIDERS).to_string())];
        all.extend(store.providers.iter().map(|one| (Some(&*one.id), one.name.clone())));
        let now = hand.provider.clone();
        if let Some(provider) = form.among(words.say(PROVIDER), &all, now.as_deref()) {
            (hand.provider, asks) = (provider.map(Into::into), true);
        }
    });
    form.ui.add_space(16.0);
    asks
}

fn overview(form: &mut Form, hand: &Hand, summary: &Summary) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let (total, measure) = (&summary.total, hand.measure);
    let rect = form.more(100.0);
    let head = words.fill(measure.total(), hand.days);
    let head = set.line(head, Theme::text(Face::Medium, TEXT_META, theme.muted), rect.width());
    form.read(rect.min + vec2(0.0, 16.0), head, theme.muted);
    let value = set.line(total.said(words, measure), Theme::text(Face::Title, TEXT_TOTAL, theme.foreground), 400.0);
    let middle = rect.top() + 54.0;
    let mut right = rect.left() + value.size().x + 12.0;
    form.read(pos2(rect.left(), middle - value.size().y / 2.0), value, theme.foreground);
    let counted = total.counted(measure);
    if measure != Measure::Turns && counted > 0 {
        let said = words.measure_of(measure, counted, total.turns);
        let is_whole = counted == total.turns;
        let said = if is_whole { said } else { format!("{} {said}", words.say(PARTIAL)) };
        let ink = if is_whole { theme.muted } else { theme.foreground };
        right = tag(form.ui, set, pos2(right, middle), &said, ink) + 8.0;
    }
    if measure == Measure::Cost && counted > 0 {
        let end = tag(form.ui, set, pos2(right, middle), words.say(NO_INVOICE), theme.muted);
        let place = Rect::from_min_max(pos2(right, middle - 10.0), pos2(end, middle + 10.0));
        form.ui.interact(place, form.ui.scope_id().with("invoice"), Sense::hover()).on_hover_text(words.say(NOTE));
    }
    let said = set.line(words.spent(total, measure), Theme::text(Face::Text, TEXT_META, theme.muted), rect.width());
    form.read(pos2(rect.left(), rect.top() + 80.0), said, theme.muted);
    shares(form, hand, summary);
    form.room(18.0);
    if total.turns == 0 {
        form.remark(&words.fill(EMPTY, hand.days), theme.muted);
    } else if total.counted(measure) == 0 {
        form.remark(&total.said(words, measure), theme.muted);
    } else {
        chart::show(form, hand, summary);
    }
    let unpriced = summary.agents.iter().filter(|(_, sum)| sum.priced == 0);
    let unpriced: Vec<_> = unpriced.map(|(agent, _)| form.view.store.agent(agent)).collect();
    if measure == Measure::Cost && !unpriced.is_empty() && total.priced > 0 {
        form.remark(&words.fill(UNPRICED, unpriced.join(", ")), theme.muted);
    }
    form.ui.add_space(12.0);
}

/// The part of each agent, on a bar and then in a list.
fn shares(form: &mut Form, hand: &Hand, summary: &Summary) {
    let theme = form.view.set.theme;
    let all = summary.total.value(hand.measure);
    let some: Vec<_> = summary.agents.iter().map(|(agent, sum)| (agent, sum.value(hand.measure))).collect();
    let some: Vec<_> = some.into_iter().filter(|(_, value)| *value > 0.0).collect();
    if !some.is_empty() {
        let bar = form.more(26.0);
        let room = bar.width() - 2.0 * (some.len() - 1) as f32;
        let mut left = bar.left();
        for (agent, value) in &some {
            let wide = (room * (value / all) as f32).max(3.0);
            let part = Rect::from_min_size(pos2(left, bar.top() + 8.0), vec2(wide, 10.0)).intersect(bar);
            form.ui.painter().rect_filled(part, RADIUS_SM, sums::colour(theme, agent));
            left += wide + 2.0;
        }
    }
    let across = if form.wide() >= 640.0 { 2 } else { 1 };
    let wide = (form.wide() - 28.0 * (across - 1) as f32) / across as f32;
    for pair in summary.agents.chunks(across) {
        let line = form.more(44.0);
        for (nth, (agent, sum)) in pair.iter().enumerate() {
            let left = line.left() + nth as f32 * (wide + 28.0);
            let place = Rect::from_min_size(pos2(left, line.top()), vec2(wide, line.height()));
            share(form, hand, place, (agent, sum), all);
        }
    }
}

fn share(form: &mut Form, hand: &Hand, place: Rect, (agent, sum): (&str, &Sum), all: f64) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let (middle, name) = (place.center().y, form.view.store.agent(agent));
    let swatch = Rect::from_center_size(pos2(place.left() + 5.0, middle), Vec2::splat(10.0));
    form.ui.painter().rect_filled(swatch, 3.0, sums::colour(theme, agent));
    logo::show(form.ui, set, agent, name, pos2(place.left() + 25.0, middle), 14.0);
    if sum.counted(hand.measure) > 0 && all > 0.0 {
        let share = words.percent((sum.value(hand.measure) / all * 100.0).round() / 100.0);
        let share = set.line(share, Theme::text(Face::Text, TEXT_META, theme.muted), 60.0);
        form.read(pos2(place.right() - share.size().x, middle - share.size().y / 2.0), share, theme.muted);
    }
    let value = Theme::text(Face::Title, TEXT_META, theme.foreground);
    let value = set.line(sum.said(words, hand.measure), value, 140.0);
    let right = place.right() - 46.0 - value.size().x;
    form.read(pos2(right, middle - value.size().y / 2.0), value, theme.foreground);
    let (left, room) = (place.left() + 40.0, right - place.left() - 50.0);
    let name = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), room);
    let under = words.counted_turns(sum, hand.measure, hand.days);
    let under = set.line(under, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    form.read(pos2(left, middle - name.size().y), name, theme.foreground);
    form.read(pos2(left, middle + 1.0), under, theme.muted);
}

/// A line of a list that is pressed whole: its place, and whether it was.
fn line(form: &mut Form, id: impl std::hash::Hash + std::fmt::Debug, tall: f32, name: &str, may: bool) -> (Rect, bool) {
    let rect = form.more(tall);
    let place = rect.expand2(vec2(8.0, 0.0));
    let id = form.ui.scope_id().with(id);
    if may {
        return (rect, crate::sheet::press(form.ui, id, place, name, Look::Bare, form.view.set.theme).clicked());
    }
    (rect, false)
}
