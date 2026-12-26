//! The days side by side, each a column of what every agent spent. The pointer or the arrow keys read one.

use super::{Hand, Summary, sums};
use crate::{
    form::Form,
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, Theme},
    times::local,
};
use egui::{
    CornerRadius, EventFilter, Key, Order as Layer, Rect, Role, Sense, StrokeKind, Vec2, WidgetInfo, pos2, vec2,
};

const LABEL: Text = Text(
    "{} per day and provider. Use the arrow keys to read each day.",
    "{} par jour et par fournisseur. Utilisez les flèches pour lire chaque jour.",
);
const TOTAL: Text = Text("Total", "Total");
const TALL: f32 = 200.0;
const TOP: f32 = 10.0;
const FOOT: f32 = 24.0;
/// The least room of a day's name.
const DAY: f32 = 64.0;

/// Where a value and a day are.
struct Plot {
    inside: Rect,
    peak: f64,
    band: f32,
}

impl Plot {
    fn y(&self, value: f64) -> f32 {
        self.inside.bottom() - (value / self.peak) as f32 * self.inside.height()
    }

    fn band(&self, day: usize) -> Rect {
        let left = self.inside.left() + self.band * day as f32;
        Rect::from_x_y_ranges(left..=left + self.band, self.inside.y_range())
    }
}

pub fn show(form: &mut Form, hand: &Hand, summary: &Summary) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let place = form.more(TALL);
    let peak = summary.days.iter().map(|(.., all)| all.value(hand.measure)).fold(0.0, f64::max);
    let ticks = sums::ticks(peak, if hand.measure == super::Measure::Turns { 1.0 } else { 0.0 });
    let meta = Theme::text(Face::Text, TEXT_META, theme.muted);
    let names: Vec<_> =
        ticks.iter().map(|tick| set.line(words.tick(hand.measure, *tick), meta.clone(), 120.0)).collect();
    let left = names.iter().map(|name| name.size().x).fold(0.0, f32::max) + 12.0;
    let inside = Rect::from_min_max(place.min + vec2(left, TOP), place.max - vec2(0.0, FOOT));
    let band = inside.width() / summary.days.len().max(1) as f32;
    let plot = Plot { inside, peak: ticks.last().copied().unwrap_or(1.0), band };
    let day = read(form, hand, summary, (place, &plot));
    for (nth, (tick, name)) in ticks.iter().zip(names).enumerate() {
        let y = plot.y(*tick).round() + 0.5;
        let ink = if nth == 0 { theme.edge } else { theme.border };
        form.ui.painter().hline(inside.x_range(), y, Theme::hairline(ink));
        let at = pos2(inside.left() - 8.0 - name.size().x, y - name.size().y / 2.0);
        form.ui.painter().galley(at, name, theme.muted);
    }
    if let Some(day) = day {
        form.ui.painter().rect_filled(plot.band(day), (band / 4.0).min(4.0), theme.hover);
    }
    columns(form, hand, summary, &plot, day);
    // The names of the days, from today back, as many as have room.
    let every = (DAY / band).ceil().max(1.0) as usize;
    for nth in (0..summary.days.len()).rev().step_by(every) {
        let name = set.line(words.short_day(summary.days[nth].0, hand.days <= 7), meta.clone(), 90.0);
        let middle = plot.band(nth).center().x;
        let left = (middle - name.size().x / 2.0).clamp(inside.left(), inside.right() - name.size().x);
        form.ui.painter().galley(pos2(left, place.bottom() - name.size().y), name, theme.muted);
    }
    if let Some(day) = day {
        tooltip(form, hand, summary, (&plot, day));
    }
}

/// Each day from the bottom up, with a hair between two agents. The others fade while one is read.
fn columns(form: &Form, hand: &Hand, summary: &Summary, plot: &Plot, day: Option<usize>) {
    let theme = form.view.set.theme;
    let thick = if plot.band >= 8.0 { plot.band * 0.68 } else { plot.band - if plot.band >= 4.0 { 2.0 } else { 1.0 } };
    let thick = thick.clamp(1.0, 28.0);
    let inks: Vec<_> = summary.agents.iter().map(|(agent, _)| sums::colour(theme, agent)).collect();
    for (nth, (_, by, _)) in summary.days.iter().enumerate() {
        let left = plot.band(nth).center().x - thick / 2.0;
        let last = by.iter().rposition(|sum| sum.value(hand.measure) > 0.0);
        let mut base = plot.inside.bottom();
        for (agent, sum) in by.iter().enumerate().filter(|(_, sum)| sum.value(hand.measure) > 0.0) {
            let tall = (sum.value(hand.measure) / plot.peak) as f32 * plot.inside.height();
            let shown = (if last == Some(agent) { tall } else { tall - 2.0 }).max(1.0);
            let part = Rect::from_min_max(pos2(left, base - shown), pos2(left + thick, base));
            let round = if last == Some(agent) { (thick / 2.0).min(shown).min(4.0) as u8 } else { 0 };
            let corners = CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
            let fades = day.is_some_and(|day| day != nth);
            let ink = if fades { inks[agent].gamma_multiply(0.45) } else { inks[agent] };
            form.ui.painter().rect_filled(part, corners, ink);
            base -= tall;
        }
    }
}

/// The day that the pointer or the keyboard is on.
fn read(form: &mut Form, hand: &Hand, summary: &Summary, (place, plot): (Rect, &Plot)) -> Option<usize> {
    let words = form.view.set.words;
    let id = form.ui.scope_id().with("chart");
    let last = summary.days.len().checked_sub(1)?;
    let said = form.ui.interact(place, id, Sense::click());
    let kept = form.ui.data(|data| data.get_temp::<usize>(id)).map(|day| day.min(last));
    let mut day = kept.filter(|_| said.has_focus());
    if said.has_focus() {
        form.ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(id, EventFilter { horizontal_arrows: true, ..EventFilter::default() });
        });
        let from = day.unwrap_or(last);
        let to = form.ui.input(|input| match () {
            () if input.key_pressed(Key::ArrowLeft) => from.saturating_sub(1),
            () if input.key_pressed(Key::ArrowRight) => (from + 1).min(last),
            () if input.key_pressed(Key::Home) => 0,
            () if input.key_pressed(Key::End) => last,
            () => from,
        });
        form.ui.data_mut(|data| data.insert_temp(id, to));
        day = Some(to);
        let edge = Theme::hairline(form.view.set.theme.edge);
        form.ui.painter().rect_stroke(place.expand(4.0), RADIUS_MD, edge, StrokeKind::Inside);
    }
    let (at, by, all) = &summary.days[day.unwrap_or(last)];
    let measure = hand.measure;
    let lines = summary.agents.iter().zip(by).filter(|(_, sum)| sum.turns > 0);
    let lines = lines.map(|((agent, _), sum)| format!("{} {}", form.view.store.agent(agent), sum.said(words, measure)));
    let lines: Vec<_> =
        [format!("{} {}", words.say(TOTAL), all.said(words, measure))].into_iter().chain(lines).collect();
    let label = words.fill(LABEL, words.say(measure.name()));
    let value = format!("{}: {}", words.date(local(*at)), lines.join(", "));
    said.widget_info(|| WidgetInfo::labeled(Role::Slider, true, &label));
    form.ui.ctx().accesskit_node_builder(id, |node| node.set_value(&*value));
    let pointed = said.hover_pos().filter(|at| at.x >= plot.inside.left());
    pointed.map(|at| (((at.x - plot.inside.left()) / plot.band) as usize).min(last)).or(day)
}

/// What the day adds up to, beside its column on the side that has room.
fn tooltip(form: &Form, hand: &Hand, summary: &Summary, (plot, day): (&Plot, usize)) {
    let (set, theme, words, measure) = (form.view.set, form.view.set.theme, form.view.set.words, hand.measure);
    let (at, by, all) = &summary.days[day];
    let head = Theme::text(Face::Title, TEXT_META, theme.foreground);
    let head = set.line(words.date(local(*at)), head, 220.0);
    let line = |ink, name: &str, sum: &sums::Sum| {
        let zero = sum.turns == 0;
        let (face, strong) = if zero { (Face::Text, theme.subtle) } else { (Face::Medium, theme.foreground) };
        let value = set.line(sum.said(words, measure), Theme::text(face, TEXT_META, strong), 120.0);
        let soft = if zero { theme.subtle } else { theme.muted };
        (ink, value, set.line(name, Theme::text(Face::Text, TEXT_META, soft), 180.0))
    };
    let agents = summary.agents.iter().zip(by).rev();
    let mut lines: Vec<_> = agents
        .map(|((agent, _), sum)| line(Some(sums::colour(theme, agent)), form.view.store.agent(agent), sum))
        .collect();
    lines.push(line(None, words.say(TOTAL), all));
    let values = lines.iter().map(|(_, value, _)| value.size().x).fold(52.0, f32::max);
    let names = lines.iter().map(|(.., name)| name.size().x).fold(0.0, f32::max);
    let wide = (20.0 + 20.0 + values + 8.0 + names).max(168.0).max(head.size().x + 20.0);
    let size = vec2(wide, 16.0 + 24.0 + 19.0 * lines.len() as f32 + 6.0);
    let middle = plot.band(day).center().x;
    let left = if middle + 12.0 + wide <= plot.inside.right() { middle + 12.0 } else { middle - 12.0 - wide };
    let place = Rect::from_min_size(pos2(left, plot.inside.top() - TOP), size);
    let layer = egui::LayerId::new(Layer::Tooltip, form.ui.scope_id().with("day"));
    let painter = form.ui.ctx().layer_painter(layer);
    painter.rect(place, RADIUS_LG, theme.surface_3, Theme::hairline(theme.edge), StrokeKind::Inside);
    painter.galley(place.min + vec2(10.0, 8.0), head, theme.foreground);
    let mut y = place.top() + 32.0;
    for (ink, value, name) in lines {
        if ink.is_none() {
            y += 3.0;
            painter.hline(place.shrink2(vec2(10.0, 0.0)).x_range(), y, Theme::hairline(theme.border));
            y += 3.0;
        }
        if let Some(ink) = ink {
            let key = Rect::from_center_size(pos2(place.left() + 16.0, y + 9.0), Vec2::new(12.0, 3.0));
            painter.rect_filled(key, 2.0, ink);
        }
        let right = place.left() + 30.0 + values;
        painter.galley(pos2(right - value.size().x, y), value, theme.foreground);
        painter.galley(pos2(right + 8.0, y), name, theme.muted);
        y += 19.0;
    }
}
