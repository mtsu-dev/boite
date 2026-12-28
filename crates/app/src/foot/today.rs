//! What was spent today: all of it, hour by hour, and by which agents.

use crate::{
    app::{Order, View},
    ask::Ask,
    menu,
    pages::{
        Page,
        usage::{
            Measure, scope,
            sums::{Sum, Summary, colour, edges},
        },
    },
    popover::{Popover, Pulled},
    store::News,
    texts::Text,
    theme::{Face, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Time,
    usage::{History, HistoryParams, Past},
};
use egui::{Id, Pos2, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

const TODAY: Text = Text("Tokens today", "Jetons du jour");
const HOURS: Text = Text("Hour by hour", "Heure par heure");
const GAPS: Text = Text("{} with no token count", "{} sans nombre de jetons");
const WIDE: f32 = 300.0;
const TALL: f32 = 56.0;
const HOUR: i64 = 3_600_000;
const TEXT_TOTAL: f32 = 20.0;

/// The hours of the day here. A day that changes its clock has one more, or one less.
fn hours() -> Vec<Time> {
    let day = edges(1);
    let [from, to] = day[..] else { return day };
    (from.0..to.0).step_by(HOUR as usize).map(Time).chain([to]).collect()
}

/// Opens it over that button, and asks for it then.
pub fn under(view: &View, button: &Response, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let popover = Popover {
        mark: icon::CHART,
        title: words.say(TODAY),
        wide: WIDE,
        end: None,
        near: None,
        busy: false,
        foot: Some((words.say(Page::Usage.name()), Order::Setting(Page::Usage, None))),
        pulled: Some((Pulled::Today, view.store.talls)),
    };
    popover.show(button, set, orders, |ui, orders| {
        if menu::opens(ui, "today") {
            let params = HistoryParams { edges: hours(), provider_id: None, project_id: None };
            for seat in scope::ready(view.machines, None) {
                let ask = Ask::of::<History>(params.clone(), |answer| {
                    News::Today(Box::new(answer.map_err(|problem| problem.message)))
                });
                orders.push(Order::Ask(ask).on(seat));
            }
        }
        let today = || view.machines.stores().filter(|(_, store)| store.connected).map(|(_, store)| &store.today);
        let mut pasts: Vec<&Past> = today().filter_map(|one| one.as_ref()?.as_ref().ok()).collect();
        // One that was asked yesterday and does not answer now has nothing of today.
        pasts.retain(|past| past.edges.first() == hours().first());
        let refusal = today().find_map(|one| one.as_ref()?.as_ref().err());
        match refusal {
            _ if !pasts.is_empty() => show(ui, view, &pasts),
            None => {
                let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 60.0), Sense::hover()).0;
                crate::sheet::spinner(ui, room.center(), 6.0, set.theme.accent_text);
            }
            Some(reason) => {
                let said = set.text(reason, Theme::text(Face::Text, TEXT_META, set.theme.muted), WIDE - 24.0);
                let room = ui.allocate_exact_size(vec2(WIDE - 16.0, said.size().y + 24.0), Sense::hover()).0;
                ui.painter().galley(room.min + vec2(4.0, 12.0), said, set.theme.muted);
            }
        }
        missing(ui, view);
    });
}

/// Which machines are not in the sum.
fn missing(ui: &mut Ui, view: &View) {
    let Some(missing) = scope::missing(view.machines, None, view.set.words) else { return };
    let set = view.set;
    let line = set.text(&missing, Theme::text(Face::Text, TEXT_META, set.theme.muted), WIDE - 24.0);
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, line.size().y + 10.0), Sense::hover()).0;
    said(ui, room, &missing);
    ui.painter().galley(room.min + vec2(4.0, 5.0), line, set.theme.muted);
}

fn show(ui: &mut Ui, view: &View, pasts: &[&Past]) {
    let (set, words, theme) = (view.set, view.set.words, view.set.theme);
    let summary = Summary::of(pasts.iter().copied(), Measure::Tokens);
    let total = summary.total.said(words, Measure::Tokens);
    let text = |text: String, face, size, ink| set.line(text, Theme::text(face, size, ink), WIDE - 100.0);
    let room = ui.allocate_exact_size(vec2(WIDE - 16.0, 34.0), Sense::hover()).0.shrink2(vec2(4.0, 0.0));
    said(ui, room, &total);
    let total = text(total, Face::Title, TEXT_TOTAL, theme.foreground);
    ui.painter().galley(pos2(room.left(), room.center().y - total.size().y / 2.0), total, theme.foreground);
    chart(ui, view, &summary);

    let all = summary.total.value(Measure::Tokens);
    let mut agents: Vec<(&String, &Sum, f64)> =
        summary.agents.iter().map(|(agent, sum)| (agent, sum, sum.value(Measure::Tokens))).collect();
    agents.retain(|(.., tokens)| *tokens > 0.0);
    agents.sort_by(|one, other| other.2.total_cmp(&one.2));
    if !agents.is_empty() {
        let bar = ui.allocate_exact_size(vec2(WIDE - 16.0, 18.0), Sense::hover()).0.shrink2(vec2(4.0, 6.0));
        let mut left = bar.left();
        for (agent, _, tokens) in &agents {
            let wide = (bar.width() * (tokens / all) as f32).max(2.0);
            let part = Rect::from_min_size(pos2(left, bar.top()), vec2((wide - 2.0).max(2.0), bar.height()));
            ui.painter().rect_filled(part.intersect(bar), RADIUS_SM, colour(theme, agent));
            left += wide;
        }
    }
    for (agent, sum, tokens) in agents {
        let line = ui.allocate_exact_size(vec2(WIDE - 16.0, 24.0), Sense::hover()).0.shrink2(vec2(4.0, 0.0));
        let name = full(view, agent);
        let (share, count) = (words.percent(tokens / all), sum.said(words, Measure::Tokens));
        said(ui, line, &format!("{name}, {share}, {count}"));
        ui.painter().circle_filled(line.left_center() + vec2(4.0, 0.0), 4.0, colour(theme, agent));
        let draw = |at: Pos2, galley: std::sync::Arc<egui::Galley>, ink| {
            ui.painter().galley(at - vec2(0.0, galley.size().y / 2.0), galley, ink);
        };
        draw(
            line.left_center() + vec2(16.0, 0.0),
            text(name.into(), Face::Text, TEXT_BODY, theme.foreground),
            theme.foreground,
        );
        let count = text(count, Face::Medium, TEXT_BODY, theme.foreground);
        let share = text(share, Face::Text, TEXT_META, theme.muted);
        let right = line.right() - count.size().x;
        draw(pos2(right - 10.0 - share.size().x, line.center().y), share, theme.muted);
        draw(pos2(right, line.center().y), count, theme.foreground);
    }
    let missing = summary.total.turns - summary.total.reported;
    if missing > 0 && summary.total.reported > 0 {
        let line = ui.allocate_exact_size(vec2(WIDE - 16.0, 24.0), Sense::hover()).0.shrink2(vec2(4.0, 0.0));
        let gaps = words.fill(GAPS, missing);
        said(ui, line, &gaps);
        let gaps = text(gaps, Face::Text, TEXT_META, theme.muted);
        ui.painter().galley(pos2(line.left(), line.center().y - gaps.size().y / 2.0), gaps, theme.muted);
    }
}

/// The whole name of an agent, on a machine that has it.
fn full<'a>(view: &View<'a>, agent: &'a str) -> &'a str {
    let known = view.machines.stores().find_map(|(_, store)| store.provider(agent));
    known.map_or(agent, |agent| &*agent.name)
}

/// A column for each hour, up to the highest.
fn chart(ui: &mut Ui, view: &View, summary: &Summary) {
    let (set, theme) = (view.set, view.set.theme);
    let place = ui.allocate_exact_size(vec2(WIDE - 16.0, TALL + 20.0), Sense::hover()).0.shrink2(vec2(4.0, 0.0));
    said(ui, place, set.words.say(HOURS));
    let ground = place.with_max_y(place.top() + TALL);
    let peak = summary.days.iter().map(|(.., all)| all.value(Measure::Tokens)).fold(0.0, f64::max);
    let step = ground.width() / summary.days.len().max(1) as f32;
    ui.painter().hline(ground.x_range(), ground.bottom(), Theme::hairline(theme.border));
    for (nth, (.., all)) in summary.days.iter().enumerate() {
        let tokens = all.value(Measure::Tokens);
        if tokens > 0.0 {
            let tall = ((tokens / peak) as f32 * TALL).max(2.0);
            let left = ground.left() + step * nth as f32;
            let column =
                Rect::from_min_max(pos2(left + 1.0, ground.bottom() - tall), pos2(left + step - 1.0, ground.bottom()));
            ui.painter().rect_filled(column, 2, theme.accent);
        }
    }
    for nth in 0..=4_u8 {
        let hour = set.line(format!("{:02}", nth * 6), Theme::text(Face::Text, TEXT_META, theme.subtle), 40.0);
        // The first and the last stay within the ends of the chart.
        let left = ground.left() + (ground.width() - hour.size().x) * f32::from(nth) / 4.0;
        ui.painter().galley(pos2(left, ground.bottom() + 2.0), hour, theme.subtle);
    }
}

fn said(ui: &Ui, place: Rect, name: &str) {
    let said = ui.interact(place, Id::unique(("today", name)), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_told_hour_by_hour() {
        let hours = hours();
        assert!((24..=26).contains(&hours.len()), "{}", hours.len());
        let now = Time::now();
        assert!(hours[0].0 <= now.0 && now.0 < hours[hours.len() - 1].0);
        assert!(hours.windows(2).all(|pair| (1..=HOUR).contains(&(pair[1].0 - pair[0].0))));
    }
}
