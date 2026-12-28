//! What was spent over a period: in all, by agent and by day, then by conversation, by project and by model.

mod chart;
mod lists;
mod said;
pub mod scope;
pub mod sums;
mod whips;

pub(super) use lists::{BREAKDOWN, THREADS};

use crate::{
    app::Seat,
    facts::Mark,
    form::{self, Form},
    logo,
    sheet::{Look, icon_button},
    texts::{ALL_MACHINES, ALL_PROJECTS, MACHINE, PROJECT, PROVIDER, Text},
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    ProjectId,
    usage::{History, HistoryParams, Past},
    whips::{Stats, StatsParams},
};
use egui::{Align2, Color32, Id, Pos2, Rect, Sense, StrokeKind, Vec2, pos2, vec2};
use scope::{Answers, Asks};
use std::{collections::BTreeMap, sync::Arc};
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
const PER_DAY: Text = Text(
    "{} per day and provider. Use the arrow keys to read each day.",
    "{} par jour et par fournisseur. Utilisez les flèches pour lire chaque jour.",
);
const TEXT_TOTAL: f32 = 38.0;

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
    /// One of the machines, or all of them.
    machine: Option<Seat>,
    provider: Option<String>,
    /// One project of a machine, or none of them for what belongs to no project there.
    project: Option<Of>,
    /// Those there were to choose from, which another choice does not take away.
    projects: Vec<(Of, String)>,
    by_day: bool,
    /// All the projects are listed.
    unfolded: bool,
    /// The tally of the Whip is in the place of what was spent.
    whips: bool,
    spent: Asks,
    cracks: Asks,
    /// What the last answers add up to, by which these were and the measure.
    made: Option<(Key, Arc<Summary>)>,
}

type Of = (Seat, Option<ProjectId>);
type Key = ((Option<Mark>, u64, Vec<Seat>), Measure);

impl Default for Hand {
    fn default() -> Self {
        Self {
            days: 30,
            measure: Measure::Tokens,
            machine: None,
            provider: None,
            project: None,
            projects: Vec::new(),
            by_day: false,
            unfolded: false,
            whips: false,
            spent: Asks::default(),
            cracks: Asks::default(),
            made: None,
        }
    }
}

impl Hand {
    fn renew(&mut self) {
        self.spent.renew();
        self.cracks.renew();
    }

    /// Whether what it lists says which machine it is of.
    fn tells(&self, form: &Form) -> bool {
        form.view.machines.is_several() && self.machine.is_none()
    }

    fn history(&self) -> HistoryParams {
        let project_id = self.project.map(|(_, project)| project);
        HistoryParams { edges: sums::edges(self.days), provider_id: self.provider.clone(), project_id }
    }

    fn summary(&mut self, spent: &Answers<Past>) -> Arc<Summary> {
        let key = (spent.key.clone(), self.measure);
        if let Some((_, made)) = self.made.as_ref().filter(|(of, _)| *of == key) {
            return made.clone();
        }
        let made = Arc::new(Summary::of(spent.of.iter().map(|(_, past)| *past), self.measure));
        self.made = Some((key, made.clone()));
        made
    }
}

pub fn show(form: &mut Form) {
    let id = Id::unique("usage page");
    let mut hand: Hand = form::hand(form.ui.ctx(), form.view.store, id);
    let machines = form.view.machines;
    // One that left the group is nothing to choose any more.
    hand.machine.take_if(|seat| machines.store(*seat).is_none());
    hand.project.take_if(|(seat, _)| machines.store(*seat).is_none());
    let chosen = if hand.whips { hand.machine } else { hand.project.map(|(seat, _)| seat).or(hand.machine) };
    let seats = scope::ready(machines, chosen);
    if hand.whips {
        let params = StatsParams { edges: sums::edges(hand.days) };
        let tally = hand.cracks.tend::<Stats>(form, &seats, |store| store.cracks, &params);
        filters(form, &mut hand, &[]);
        unsaid(form, &hand, chosen, (&tally.refused, tally.waits, tally.of.is_empty()));
        if !tally.of.is_empty() {
            whips::show(form, &tally.of);
        }
    } else {
        let params = hand.history();
        let spent = hand.spent.tend::<History>(form, &seats, |store| store.turns, &params);
        filters(form, &mut hand, &spent.of);
        unsaid(form, &hand, chosen, (&spent.refused, spent.waits, spent.of.is_empty()));
        if !spent.of.is_empty() {
            let summary = hand.summary(&spent);
            form.card("", |form| overview(form, &hand, &summary));
            if summary.total.turns > 0 {
                lists::show(form, &mut hand, &spent.of, &summary);
            }
        }
    }
    form::keep(form.ui.ctx(), form.view.store, id, hand);
}

/// What is not in the sum, and why.
fn unsaid(form: &mut Form, hand: &Hand, chosen: Option<Seat>, said: (&[(Seat, &str)], bool, bool)) {
    let ((refused, waits, is_empty), machines) = (said, form.view.machines);
    let named = machines.is_several() && hand.machine.is_none() && hand.project.is_none();
    for (seat, reason) in refused {
        let reason = if named { format!("{}: {reason}", machines.name(*seat)) } else { (*reason).to_string() };
        form.card("", |form| form.note(&reason, form.view.set.theme.danger));
    }
    let missing = scope::missing(machines, chosen, form.view.set.words);
    if is_empty && (waits || refused.is_empty() && missing.is_none()) {
        form.card("", |form| form.wait());
    }
    if let Some(missing) = missing {
        form.card("", |form| form.note(&missing, form.view.set.theme.muted));
    }
}

/// What of all that was spent shows. Another choice is another question.
fn filters(form: &mut Form, hand: &mut Hand, spent: &[(Seat, &Past)]) {
    let (words, machines) = (form.view.set.words, form.view.machines);
    let end = pos2(form.ui.cursor().left() + form.ui.available_width() - 16.0, form.ui.cursor().top() + 18.0);
    if icon_button(form.ui, form.view.set, end, icon::REFRESH, 15.0, words.say(REFRESH), true) {
        hand.spent.again();
        hand.cracks.again();
    }
    let mut ends = 28.0;
    if hand.whips || form.view.store.whip.is_some() {
        whips::way(form, end - vec2(13.0, 0.0), &mut hand.whips);
        ends += whips::SIGN;
    }
    form.row(|form| {
        // What does not fit before the buttons goes under.
        form.ui.set_max_width(form.ui.available_width() - ends);
        let ranges = [7, 30, 90].map(|days| (days, words.fill(DAYS, days)));
        if let Some(days) = form.tabs(words.say(RANGE), &ranges, hand.days) {
            hand.days = days;
            hand.renew();
        }
        if !hand.whips {
            let measures = Measure::ALL.map(|one| (one, words.say(one.name()).to_string()));
            hand.measure = form.tabs(words.say(MEASURE), &measures, hand.measure).unwrap_or(hand.measure);
        }
        if machines.is_several() {
            // There are three menus now, which stay together.
            form.ui.end_row();
            let mut all = vec![(None, words.say(ALL_MACHINES).to_string())];
            all.extend(machines.all().iter().map(|(seat, _)| (Some(*seat), machines.name(*seat).to_string())));
            if let Some(machine) = form.among(words.say(MACHINE), &all, hand.machine) {
                (hand.machine, hand.provider, hand.project) = (machine, None, None);
                hand.projects.clear();
                hand.renew();
            }
        }
        if !hand.whips {
            narrow(form, hand, spent);
        }
    });
    form.ui.add_space(16.0);
}

/// One project, and one agent.
fn narrow(form: &mut Form, hand: &mut Hand, spent: &[(Seat, &Past)]) {
    let (words, machines) = (form.view.set.words, form.view.machines);
    if hand.project.is_none() && !spent.is_empty() {
        let tells = hand.tells(form);
        let all = spent.iter().flat_map(|(seat, past)| past.projects.iter().map(|one| (*seat, one)));
        let named = all.map(|(seat, one)| {
            let name = lists::project(form, seat, one);
            let name = if tells { format!("{name} · {}", machines.name(seat)) } else { name };
            ((seat, one.project_id), name)
        });
        hand.projects = named.collect();
    }
    if hand.projects.len() > 1 || hand.project.is_some() {
        let mut all = vec![(None, words.say(ALL_PROJECTS).to_string())];
        all.extend(hand.projects.iter().map(|(of, name)| (Some(*of), name.clone())));
        if let Some(project) = form.among(words.say(PROJECT), &all, hand.project) {
            hand.project = project;
            hand.renew();
        }
    }
    // One that is on no machine any more has what was spent with it.
    let mut agents: BTreeMap<&str, &str> = BTreeMap::new();
    for row in spent.iter().flat_map(|(_, past)| &past.rows) {
        agents.insert(&row.provider_id, &row.provider_id);
    }
    let of = |seat: &Seat| hand.machine.is_none_or(|one| one == *seat);
    let some = machines.stores().filter(|(seat, _)| of(seat)).flat_map(|(_, store)| &store.providers);
    let some: Vec<_> = some.map(|one| (&*one.id, &*one.name)).collect();
    let mut all = vec![(None, words.say(ALL_PROVIDERS).to_string())];
    for (id, name) in &some {
        agents.remove(id);
        if !all.iter().any(|(other, _)| other == &Some(*id)) {
            all.push((Some(*id), (*name).to_string()));
        }
    }
    all.extend(agents.into_iter().map(|(id, name)| (Some(id), name.to_string())));
    let now = hand.provider.clone();
    if let Some(provider) = form.among(words.say(PROVIDER), &all, now.as_deref()) {
        hand.provider = provider.map(Into::into);
        hand.renew();
    }
}

/// A word on what the total stands on, with only a line around it. Gives where it ends.
fn pill(form: &Form, left: Pos2, text: &str, (ink, edge): (Color32, Color32)) -> f32 {
    let said = form.view.set.line(text, Theme::text(Face::Text, TEXT_META, ink), 300.0);
    let place = Align2::LEFT_CENTER.anchor_size(left, said.size() + vec2(22.0, 6.0));
    form.ui.painter().rect_stroke(place, place.height() / 2.0, Theme::hairline(edge), StrokeKind::Inside);
    form.read(place.min + vec2(11.0, 3.0), said, ink);
    place.right()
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
        let edge = if is_whole { theme.border } else { theme.edge };
        right = pill(form, pos2(right, middle), &said, (ink, edge)) + 8.0;
    }
    if measure == Measure::Cost && counted > 0 {
        let end = pill(form, pos2(right, middle), words.say(NO_INVOICE), (theme.muted, theme.border));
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
        let label = words.fill(PER_DAY, words.say(measure.name()));
        let parts =
            summary.agents.iter().map(|(agent, _)| (form.view.machines.agent(agent), sums::colour(theme, agent)));
        chart::show(form, &chart::Of { summary, measure, label, parts: parts.collect() });
    }
    let unpriced = summary.agents.iter().filter(|(_, sum)| sum.priced == 0);
    let unpriced: Vec<_> = unpriced.map(|(agent, _)| form.view.machines.agent(agent)).collect();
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
    let (middle, name) = (place.center().y, form.view.machines.agent(agent));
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
