//! Who spent the most: the conversations, the projects, then each model or each day in figures.

use super::{
    Hand, Measure, line,
    sums::{self, Sum, Summary},
};
use crate::{
    app::{Order, Seat, Shown},
    form::Form,
    logo,
    texts::{ARCHIVED, INPUT, MODEL, OUTPUT, PROJECTS, Text, UNTITLED},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme},
    times::local,
    tip,
};
use api::{
    ThreadId,
    usage::{Origin, Past, Pricing, Project, Spender},
};
use egui::{Color32, Rect, Sense, StrokeKind, Vec2, epaint::RectShape, pos2, vec2};

pub const THREADS: Text = Text("Biggest conversations", "Conversations les plus gourmandes");
const NO_THREAD: Text =
    Text("No conversations to rank for this measure.", "Aucune conversation à classer pour cette mesure.");
const BIGGEST: Text = Text("Biggest", "Le plus gros");
const NO_PROJECT_RANKED: Text =
    Text("No projects to rank for this measure.", "Aucun projet à classer pour cette mesure.");
const NO_PROJECT: Text = Text("No project", "Sans projet");
const REMOVED_PROJECT: Text = Text("Removed project", "Projet retiré");
const REMOVED: Text = Text("Removed", "Retiré");
const MORE: Text = Text("Show all {}", "Voir les {}");
const LESS: Text = Text("Show fewer", "En voir moins");
pub const BREAKDOWN: Text = Text("Breakdown", "Détail");
const BY_MODEL: Text = Text("By model", "Par modèle");
const BY_DAY: Text = Text("By day", "Par jour");
const DAY: Text = Text("Day", "Jour");
const CACHE: Text = Text("Cache", "Cache");
const ANY_MODEL: Text = Text("Provider choice", "Choix du fournisseur");
const PRICE_OF: Text = Text("the price of {}", "prix de {}");
const LIVE: Text = Text("Prices from {}", "Prix de {}");
const SHIPPED: Text = Text(
    "Prices from the list shipped with this Boite, dated {}. New models get a price once it can reach models.dev.",
    "Prix de la liste livrée avec ce Boite, datée du {}. Les nouveaux modèles ont un prix dès qu'il peut joindre models.dev.",
);
const RANKED: usize = 10;
const FEW: usize = 6;
/// The size of the highest value.
const LARGE: f32 = 20.0;
const LINE: f32 = 57.0;
const FIRST: f32 = 98.0;
/// Under the ground of the first one.
const UNDER_FIRST: f32 = 8.0;

/// What a project is called.
pub fn project(form: &Form, seat: Seat, one: &Project) -> String {
    let words = form.view.set.words;
    let Some(id) = one.project_id else { return words.say(NO_PROJECT).into() };
    let store = form.view.machines.store(seat);
    let listed = || store.and_then(|store| store.project(id)).map(|project| project.name.clone());
    one.name.clone().or_else(listed).unwrap_or_else(|| words.say(REMOVED_PROJECT).into())
}

pub(super) fn show(form: &mut Form, hand: &mut Hand, spent: &[(Seat, &Past)], summary: &Summary) {
    let words = form.view.set.words;
    let value = |one: &Spender| sums::value(hand.measure, one.turns, &one.usage);
    let threads = spent.iter().flat_map(|(seat, past)| past.threads.iter().map(|one| (*seat, one)));
    let mut threads: Vec<_> = threads.filter(|(_, one)| value(one) > 0.0).collect();
    threads.sort_by(|(_, one), (_, other)| value(other).total_cmp(&value(one)));
    let tells = hand.tells(form);
    form.card(words.say(THREADS), |form| {
        if threads.is_empty() {
            return form.note(words.say(NO_THREAD), form.view.set.theme.muted);
        }
        form.ui.add_space(8.0);
        let peak = value(threads[0].1);
        for (nth, (seat, one)) in threads.iter().take(RANKED).enumerate() {
            spender(form, hand.measure, (*seat, one, tells), (nth == 0, value(one), peak));
        }
        form.ui.add_space(8.0);
    });
    if hand.project.is_none() && spent.iter().any(|(_, past)| !past.projects.is_empty()) {
        projects(form, hand, spent);
    }
    // One that asked for them today knows more than one that has the list it came with.
    let all = || spent.iter().map(|(_, past)| &past.pricing);
    if let Some(pricing) = all().find(|one| matches!(one.origin, Origin::Live)).or_else(|| all().next()) {
        breakdown(form, hand, summary, pricing);
    }
}

fn spender(
    form: &mut Form,
    measure: Measure,
    (seat, one, tells): (Seat, &Spender, bool),
    (first, value, peak): (bool, f64, f64),
) {
    let (theme, words) = (form.view.set.theme, form.view.set.words);
    let turns = on(form, words.turns(one.turns), tells.then_some(seat));
    let ink = sums::colour(theme, &one.provider_id);
    let ranked = Ranked {
        provider: &one.provider_id,
        title: &one.title,
        over: first.then(|| words.say(BIGGEST)),
        under: turns,
        more: one.archived.then(|| words.say(ARCHIVED)),
        value: words.measured(measure, value),
        share: (value / peak) as f32,
        ink,
        ground: first.then_some(theme.surface_3),
    };
    ranked.thread(form, (seat, one.thread_id));
}

/// Some words, and maybe the machine that they are of.
pub fn on(form: &Form, said: String, seat: Option<Seat>) -> String {
    match seat {
        Some(seat) => format!("{said} · {}", form.view.machines.name(seat)),
        None => said,
    }
}

/// One of those that had the most: what it is, a few words under that, and its part of the highest value. The first of
/// them is on a ground of its own, and larger.
pub struct Ranked<'a> {
    pub provider: &'a str,
    pub title: &'a str,
    /// Written over its name.
    pub over: Option<&'a str>,
    pub under: String,
    pub more: Option<&'a str>,
    pub value: String,
    pub share: f32,
    pub ink: Color32,
    pub ground: Option<Color32>,
}

impl Ranked<'_> {
    /// A conversation, which opens when it is still there.
    pub fn thread(mut self, form: &mut Form, (seat, id): (Seat, ThreadId)) {
        if self.title.is_empty() {
            self.title = form.view.set.words.say(UNTITLED);
        }
        let is_here = form.view.machines.store(seat).is_some_and(|store| store.thread(id).is_some());
        let ground = form.ui.painter().add(egui::Shape::Noop);
        let (rect, pressed) =
            line(form, (seat, id), if self.ground.is_some() { FIRST } else { LINE }, self.title, is_here);
        if pressed {
            form.orders.push(Order::Show(Shown::Thread(id)).on(seat));
        }
        let Some(fill) = self.ground else { return self.show(form, rect) };
        let edge = Theme::hairline(form.view.set.theme.border);
        let place = rect.expand2(vec2(8.0, 0.0)).with_max_y(rect.bottom() - UNDER_FIRST);
        form.ui.painter().set(ground, RectShape::new(place, RADIUS_MD, fill, edge, StrokeKind::Inside));
        self.show(form, rect.with_max_y(rect.bottom() - UNDER_FIRST).shrink2(vec2(4.0, 0.0)));
    }

    /// Anything else, on a line that only says it.
    pub fn plain(self, form: &mut Form) {
        let rect = form.more(LINE);
        self.show(form, rect);
    }

    fn show(self, form: &Form, rect: Rect) {
        let (set, theme) = (form.view.set, form.view.set.theme);
        let (tile, logo) = if self.ground.is_some() { (40.0, 20.0) } else { (28.0, 16.0) };
        let tile = Rect::from_min_size(pos2(rect.left(), rect.center().y - tile / 2.0), Vec2::splat(tile));
        let ink = sums::colour(theme, self.provider);
        form.ui.painter().rect_filled(tile, RADIUS_SM, ink.gamma_multiply(0.2));
        logo::show(form.ui, set, self.provider, form.view.machines.agent(self.provider), tile.center(), logo);
        let room = rect.with_min_x(tile.right() + 10.0);
        let first = self.ground.is_some();
        let room = if let Some(over) = self.over {
            let over = set.line(over, Theme::text(Face::Text, TEXT_META, theme.muted), room.width() - 190.0);
            let half = (over.size().y + 2.0) / 2.0;
            form.read(pos2(room.left(), room.center().y - 20.0 - half), over, theme.muted);
            room.translate(vec2(0.0, half))
        } else {
            room
        };
        named(form, room, (self.title, theme.foreground), &self.under, self.more);
        amount(form, rect, (self.value, first), self.share, self.ink);
    }
}

/// A name over a few words, and maybe one more beside them.
fn named(form: &Form, room: Rect, (name, ink): (&str, Color32), under: &str, more: Option<&str>) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let wide = room.width() - 190.0;
    let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), wide);
    let under = set.line(under, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let (at, after) = (pos2(room.left(), room.center().y - name.size().y), under.size().x);
    form.read(at, name, ink);
    let middle = room.center().y + 1.0 + under.size().y / 2.0;
    form.read(pos2(room.left(), room.center().y + 1.0), under, theme.muted);
    if let Some(more) = more {
        // Only a line around it: it says what became of the conversation, and is not to be pressed.
        let more = set.line(more, Theme::text(Face::Text, TEXT_META, theme.muted), 220.0);
        let frame = Rect::from_min_size(
            pos2(room.left() + after + 6.0, middle - more.size().y / 2.0 - 1.0),
            more.size() + vec2(12.0, 2.0),
        );
        form.ui.painter().rect_stroke(frame, RADIUS_SM, Theme::hairline(theme.border), StrokeKind::Inside);
        form.read(frame.min + vec2(6.0, 1.0), more, theme.muted);
    }
}

/// A value over its part of the highest one.
fn amount(form: &Form, rect: Rect, (value, first): (String, bool), share: f32, ink: Color32) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let (size, thick) = if first { (LARGE, 6.0) } else { (TEXT_BODY, 4.0) };
    let value = set.line(value, Theme::text(Face::Title, size, theme.foreground), 150.0);
    let at = pos2(rect.right() - value.size().x, rect.center().y - value.size().y + 2.0);
    form.read(at, value, theme.foreground);
    let track = Rect::from_min_size(pos2(rect.right() - 150.0, rect.center().y + 7.0), vec2(150.0, thick));
    form.ui.painter().rect_filled(track, thick / 2.0, theme.surface_3);
    form.ui.painter().rect_filled(track.with_max_x(track.left() + 150.0 * share.clamp(0.0, 1.0)), thick / 2.0, ink);
}

fn projects(form: &mut Form, hand: &mut Hand, spent: &[(Seat, &Past)]) {
    let (words, theme, measure) = (form.view.set.words, form.view.set.theme, hand.measure);
    let value = |one: &Project| sums::value(measure, one.turns, &one.usage);
    let all = spent.iter().flat_map(|(seat, past)| past.projects.iter().map(|one| (*seat, one)));
    let mut all: Vec<_> = all.filter(|(_, one)| value(one) > 0.0).collect();
    all.sort_by(|(_, one), (_, other)| value(other).total_cmp(&value(one)));
    let tells = hand.tells(form);
    form.card(words.say(PROJECTS), |form| {
        let Some(peak) = all.first().map(|(_, one)| value(one)) else {
            return form.note(words.say(NO_PROJECT_RANKED), theme.muted);
        };
        form.ui.add_space(8.0);
        for (seat, one) in all.iter().take(if hand.unfolded { usize::MAX } else { FEW }) {
            let name = project(form, *seat, one);
            let (rect, pressed) = line(form, ("project", seat, one.project_id), LINE, &name, true);
            if pressed {
                hand.project = Some((*seat, one.project_id));
                hand.renew();
            }
            let ink = if one.removed { theme.muted } else { theme.foreground };
            let under = on(form, words.turns(one.turns), tells.then_some(*seat));
            named(form, rect, (&name, ink), &under, one.removed.then(|| words.say(REMOVED)));
            let bar = theme.foreground.gamma_multiply(0.45);
            amount(form, rect, (words.measured(measure, value(one)), false), (value(one) / peak) as f32, bar);
        }
        if all.len() > FEW {
            let name = if hand.unfolded { words.say(LESS).to_string() } else { words.fill(MORE, all.len()) };
            let rect = form.more(44.0);
            let wide = crate::form::button_wide(form.view.set, &name);
            let mut right = rect.left() + wide - 8.0;
            if form.end(&mut right, rect.center().y, (None, &name), crate::sheet::Look::Bare).clicked() {
                hand.unfolded = !hand.unfolded;
            }
        }
        form.ui.add_space(8.0);
    });
}

/// The figures of each model, or of each day that had a turn, the last one first.
fn breakdown(form: &mut Form, hand: &mut Hand, summary: &Summary, pricing: &Pricing) {
    let words = form.view.set.words;
    form.card(words.say(BREAKDOWN), |form| {
        let ways = [(false, words.say(BY_MODEL).to_string()), (true, words.say(BY_DAY).to_string())];
        if let Some(by_day) = form.ways(words.say(BREAKDOWN), &ways, hand.by_day) {
            hand.by_day = by_day;
        }
        head(form, if hand.by_day { DAY } else { MODEL });
        if hand.by_day {
            for (at, _, sum) in summary.days.iter().rev().filter(|(.., sum)| sum.turns > 0) {
                let rect = form.room(38.0);
                let day = words.date(local(*at));
                let theme = form.view.set.theme;
                let day = form.view.set.line(day, Theme::text(Face::Text, TEXT_META, theme.foreground), 200.0);
                form.read(pos2(rect.left(), rect.center().y - day.size().y / 2.0), day, theme.foreground);
                figures(form, rect, sum);
            }
        } else {
            summary.models.iter().for_each(|one| model(form, one));
        }
        let when = words.date(local(pricing.updated_at));
        let said = match pricing.origin {
            Origin::Live => {
                let source = pricing.source.trim_start_matches("https://").split('/').next().unwrap_or_default();
                let checked = words.moment(pricing.updated_at);
                let checked = words.either(format!("checked {checked}"), format!("vérifiés {checked}"));
                format!("{}, {checked}.", words.fill(LIVE, source))
            }
            Origin::Bundled => words.fill(SHIPPED, when),
        };
        form.ui.add_space(8.0);
        form.remark(&said, form.view.set.theme.muted);
        form.ui.add_space(8.0);
    });
}

/// What a model is called by who has it.
pub fn model_name<'a>(form: &Form<'a>, provider: &str, id: Option<&'a str>) -> &'a str {
    let agents = form.view.machines.stores().filter_map(|(_, store)| store.provider(provider));
    let known = agents.flat_map(|agent| &agent.models);
    let known = known.filter(|model| Some(&*model.id) == id).map(|model| &*model.name).next();
    known.or(id).unwrap_or(form.view.set.words.say(ANY_MODEL))
}

fn model(form: &mut Form, one: &sums::ModelSum) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let rect = form.room(50.0);
    let middle = rect.center().y;
    let swatch = Rect::from_center_size(pos2(rect.left() + 5.0, middle), Vec2::splat(10.0));
    form.ui.painter().rect_filled(swatch, 3.0, sums::colour(theme, &one.provider));
    let name = model_name(form, &one.provider, one.model.as_deref());
    let room = (rect.width() - numbers(rect.width()).len() as f32 * COLUMN - 60.0).max(80.0);
    let title = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), room);
    let agent = form.view.machines.agent(&one.provider);
    let agent = set.line(agent, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let left = rect.left() + 20.0;
    let note = words.price_note(one);
    tip::show(
        form.ui,
        set,
        pos2(left + title.size().x, middle - title.size().y / 2.0),
        &words.fill(PRICE_OF, name),
        &[("", &note)],
    );
    form.read(pos2(left, middle - title.size().y), title, theme.foreground);
    form.read(pos2(left, middle + 1.0), agent, theme.muted);
    figures(form, rect, &one.sum);
}

const COLUMN: f32 = 96.0;

/// The columns that have room, by their name and what they say of a sum, from the last back.
fn numbers(wide: f32) -> Vec<Column> {
    let whole: [(Column, bool); 6] = [
        (Column::Cost, true),
        (Column::Cache, false),
        (Column::Output, false),
        (Column::Input, false),
        (Column::Tokens, true),
        (Column::Turns, true),
    ];
    whole.into_iter().filter(|(_, stays)| *stays || wide > 700.0).map(|(column, _)| column).collect()
}

#[derive(Clone, Copy)]
enum Column {
    Turns,
    Tokens,
    Input,
    Output,
    Cache,
    Cost,
}

impl Column {
    const fn name(self) -> Text {
        match self {
            Self::Turns => Measure::Turns.name(),
            Self::Tokens => Measure::Tokens.name(),
            Self::Input => INPUT,
            Self::Output => OUTPUT,
            Self::Cache => CACHE,
            Self::Cost => Measure::Cost.name(),
        }
    }

    /// What it says of a sum. What no turn told is not a zero.
    fn said(self, words: &crate::words::Words, sum: &Sum) -> String {
        let usage = &sum.usage;
        let part = match self {
            Self::Turns => return sum.said(words, Measure::Turns),
            Self::Tokens => return sum.said(words, Measure::Tokens),
            Self::Cost => return sum.said(words, Measure::Cost),
            Self::Input => usage.input_tokens,
            Self::Output => usage.output_tokens,
            Self::Cache => usage.cache_read_tokens + usage.cache_write_tokens,
        };
        if sum.reported == 0 { sum.said(words, Measure::Tokens) } else { words.short(part) }
    }
}

fn head(form: &mut Form, first: Text) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let rect = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 30.0), Sense::hover()).0;
    let rect = rect.shrink2(vec2(20.0, 0.0));
    let line = |text| set.line(set.words.say(text), Theme::text(Face::Medium, TEXT_META, theme.muted), COLUMN);
    let name = line(first);
    form.ui.painter().galley(pos2(rect.left(), rect.center().y - name.size().y / 2.0), name, theme.muted);
    for (nth, column) in numbers(rect.width()).into_iter().enumerate() {
        let name = line(column.name());
        let at = pos2(rect.right() - COLUMN * nth as f32 - name.size().x, rect.center().y - name.size().y / 2.0);
        form.ui.painter().galley(at, name, theme.muted);
    }
}

fn figures(form: &Form, rect: Rect, sum: &Sum) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    for (nth, column) in numbers(rect.width()).into_iter().enumerate() {
        let is_told = match column {
            Column::Turns => true,
            Column::Cost => sum.priced > 0,
            _ => sum.reported > 0,
        };
        let ink = if is_told { theme.foreground } else { theme.muted };
        let said = set.line(column.said(set.words, sum), Theme::text(Face::Text, TEXT_META, ink), COLUMN - 6.0);
        let at = pos2(rect.right() - COLUMN * nth as f32 - said.size().x, rect.center().y - said.size().y / 2.0);
        form.read(at, said, ink);
    }
}
