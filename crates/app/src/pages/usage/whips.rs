//! The tally of the Whip, in the place of what was spent: how many times it cracked, over which conversations and which
//! models.

use super::{
    Measure, TEXT_TOTAL, chart,
    lists::{Ranked, model_name, on},
    sums::{Sum, Summary},
};
use crate::{
    app::Seat,
    form::{Form, TEXT_HEAD},
    sheet::{Look, icon_button},
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    Time,
    whips::{OfModel, Tally},
};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::cmp::Reverse;

const WHIP: Text = Text("Whip", "Fouet");
const SHOW: Text = Text("Show the Whip tally", "Voir le compteur du fouet");
const HIDE: Text = Text("Back to usage", "Retour à la consommation");
const BEST: Text = Text("Best day", "Record");
const STREAK: Text = Text("Streak", "Série");
const ALL_TIME: Text = Text("All time", "Depuis toujours");
const NO_DAY: Text = Text("None yet", "Aucun");
const SERIES: Text = Text("Cracks", "Coups");
const PER_DAY: Text = Text(
    "Whip cracks per day. Use the arrow keys to read each day.",
    "Coups de fouet par jour. Utilisez les flèches pour lire chaque jour.",
);
const THREADS: Text = Text("Most whipped conversations", "Conversations les plus fouettées");
const MODELS: Text = Text("Most whipped models", "Modèles les plus fouettés");
const FIRST: Text = Text("Favourite target", "Cible préférée");
const EMPTY: Text = Text(
    "No crack in {} days. Throw the Whip from the bottom controls and flick it over a conversation: every crack lands here.",
    "Aucun coup en {} jours. Lancez le fouet depuis les commandes du bas et faites-le claquer sur une conversation\u{a0}: chaque coup arrive ici.",
);

const RANKED: usize = 10;
/// How wide the sign of the Whip is beside the choices.
pub const SIGN: f32 = 26.0;

/// The button that goes from one to the other, which ends there: a sign beside the choices of the usage, which leave it
/// no more room. Says whether it was pressed.
pub fn way(form: &mut Form, end: Pos2, whips: &mut bool) -> bool {
    let (set, words) = (form.view.set, form.view.set.words);
    let is_pressed = if *whips {
        let pressed = form.end(&mut { end.x }, end.y, (Some(icon::WHIP), words.say(WHIP)), Look::Outline);
        form.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_toggled(true.into()));
        pressed.on_hover_text(words.say(HIDE)).clicked()
    } else {
        icon_button(form.ui, set, end - vec2(SIGN / 2.0, 0.0), icon::WHIP, 15.0, words.say(SHOW), true)
    };
    *whips ^= is_pressed;
    is_pressed
}

pub fn show(form: &mut Form, all: &[(Seat, &Tally)]) {
    let (tally, seats) = whole(all);
    let tally = &tally;
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    form.card("", |form| {
        hero(form, tally);
        facts(form, tally);
        form.room(18.0);
        if tally.total == 0 {
            form.remark(&words.fill(EMPTY, tally.buckets.len()), theme.muted);
        } else {
            let (summary, label) = (days(tally), words.say(PER_DAY).into());
            let parts = vec![(words.say(SERIES), theme.accent)];
            chart::show(form, &chart::Of { summary: &summary, measure: Measure::Turns, label, parts });
        }
        form.ui.add_space(12.0);
    });
    if tally.total == 0 {
        return;
    }
    let peak = |count: Option<u64>| count.unwrap_or(1).max(1) as f32;
    form.card(words.say(THREADS), |form| {
        form.ui.add_space(8.0);
        let peak = peak(tally.threads.first().map(|one| one.count));
        for (nth, one) in tally.threads.iter().enumerate() {
            let model = model_name(form, &one.provider_id, one.model.as_deref());
            let machine = form.view.machines.is_several().then_some(seats[nth]);
            let last = on(form, words.cracked(one.last_at), machine);
            let first = if nth == 0 { format!("{} · ", words.say(FIRST)) } else { String::new() };
            let ranked = Ranked {
                provider: &one.provider_id,
                title: &one.title,
                under: format!("{first}{model} · {last}"),
                more: None,
                value: words.cracks(one.count),
                share: one.count as f32 / peak,
                ink: theme.accent,
                ground: (nth == 0).then_some(theme.accent_soft),
            };
            ranked.thread(form, (seats[nth], one.thread_id));
        }
        form.ui.add_space(8.0);
        if tally.unattributed > 0 {
            form.remark(&words.astray(tally.unattributed), theme.muted);
            form.ui.add_space(8.0);
        }
    });
    if tally.models.is_empty() {
        return;
    }
    form.card(words.say(MODELS), |form| {
        form.ui.add_space(8.0);
        let peak = peak(tally.models.first().map(|one| one.count));
        for one in &tally.models {
            let ranked = Ranked {
                provider: &one.provider_id,
                title: model_name(form, &one.provider_id, one.model.as_deref()),
                under: form.view.machines.agent(&one.provider_id).into(),
                more: None,
                value: words.cracks(one.count),
                share: one.count as f32 / peak,
                ink: super::sums::colour(theme, &one.provider_id),
                ground: None,
            };
            ranked.plain(form);
        }
        form.ui.add_space(8.0);
    });
}

/// What all of them counted, and the machine of each of the conversations that had the most.
fn whole(all: &[(Seat, &Tally)]) -> (Tally, Vec<Seat>) {
    let sum = |of: fn(&Tally) -> u64| all.iter().map(|(_, one)| of(one)).sum();
    let edges = all.first().map(|(_, one)| one.edges.clone()).unwrap_or_default();
    let days = 0..edges.len().saturating_sub(1);
    let buckets = days.map(|day| all.iter().filter_map(|(_, one)| one.buckets.get(day)).sum()).collect();
    let threads = all.iter().flat_map(|(seat, one)| one.threads.iter().map(|thread| (*seat, thread.clone())));
    let mut threads: Vec<_> = threads.collect();
    threads.sort_by_key(|(_, one)| Reverse((one.count, one.last_at)));
    let mut models: Vec<OfModel> = Vec::new();
    for one in all.iter().flat_map(|(_, one)| &one.models) {
        match models.iter_mut().find(|has| (&has.provider_id, &has.model) == (&one.provider_id, &one.model)) {
            Some(has) => has.count += one.count,
            None => models.push(one.clone()),
        }
    }
    models.sort_by_key(|one| Reverse(one.count));
    models.truncate(RANKED);
    let (seats, threads) = threads.into_iter().take(RANKED).unzip();
    let tally = Tally {
        edges,
        buckets,
        total: sum(|one| one.total),
        unattributed: sum(|one| one.unattributed),
        threads,
        models,
        all_time: sum(|one| one.all_time),
        last_at: all.iter().filter_map(|(_, one)| one.last_at).max(),
    };
    (tally, seats)
}

/// How many there were over all these days, beside the mark of the Whip.
fn hero(form: &mut Form, tally: &Tally) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let rect = form.more(84.0);
    let tile = Rect::from_min_size(pos2(rect.left(), rect.top() + 20.0), Vec2::splat(56.0));
    form.ui.painter().rect_filled(tile, RADIUS_LG, theme.accent_soft);
    let mark = set.icon(icon::WHIP, 30.0, theme.accent_text);
    form.ui.painter().galley(tile.center() - mark.size() / 2.0, mark, theme.accent_text);
    let (left, room) = (tile.right() + 14.0, rect.right() - tile.right() - 14.0);
    let total = words.measured(Measure::Turns, tally.total as f64);
    let total = set.line(total, Theme::text(Face::Title, TEXT_TOTAL, theme.foreground), room);
    let said = words.cracks_in(tally.total, tally.buckets.len());
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), room);
    let top = tile.center().y - (total.size().y + said.size().y) / 2.0;
    let under = top + total.size().y;
    form.read(pos2(left, top), total, theme.foreground);
    form.read(pos2(left, under), said, theme.muted);
}

/// Today, the best day, the days in a row, and since ever: side by side, or two by two where that is too narrow.
fn facts(form: &mut Form, tally: &Tally) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let count = |count: u64| words.measured(Measure::Turns, count as f64);
    let today = tally.buckets.last().copied().unwrap_or_default();
    let best = best(tally)
        .map_or((words.say(NO_DAY).to_string(), String::new()), |(at, most)| (count(most), words.short_day(at, false)));
    let facts = [
        (words.day(Time::now()), count(today), String::new()),
        (words.say(BEST).into(), best.0, best.1),
        (words.say(STREAK).into(), words.days(streak(&tally.buckets)), String::new()),
        (words.say(ALL_TIME).into(), count(tally.all_time), String::new()),
    ];
    let across = if form.wide() >= 520.0 { 4 } else { 2 };
    form.more(10.0);
    for (row, some) in facts.chunks(across).enumerate() {
        let line = form.more(66.0);
        let wide = (line.width() - 8.0 * (across - 1) as f32) / across as f32;
        for (nth, (name, value, more)) in some.iter().enumerate() {
            let at = pos2(line.left() + nth as f32 * (wide + 8.0), line.top());
            let place = Rect::from_min_size(at, vec2(wide, 58.0));
            let is_lit = row == 0 && nth == 0 && today > 0;
            let ground = if is_lit { theme.accent_soft } else { theme.foreground.gamma_multiply(0.05) };
            form.ui.painter().rect_filled(place, RADIUS_MD, ground);
            let ink = if is_lit { theme.accent_text } else { theme.foreground };
            let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), wide - 24.0);
            let value = set.line(value, Theme::text(Face::Title, TEXT_HEAD, ink), wide - 24.0);
            let (left, base, after) = (place.left() + 12.0, place.bottom() - 9.0, value.size().x + 6.0);
            form.read(pos2(left, place.top() + 8.0), name, theme.muted);
            form.read(pos2(left, base - value.size().y), value, ink);
            if !more.is_empty() {
                let more = set.line(more, Theme::text(Face::Text, TEXT_META, theme.muted), wide - 24.0 - after);
                form.read(pos2(left + after, base - 1.0 - more.size().y), more, theme.muted);
            }
        }
    }
}

/// The day that had the most, the last of equals.
fn best(tally: &Tally) -> Option<(Time, u64)> {
    let days = tally.edges.iter().copied().zip(tally.buckets.iter().copied());
    days.filter(|(_, count)| *count > 0).max_by_key(|(_, count)| *count)
}

/// How many days in a row had one until today, or until yesterday while today has none: it is not over.
fn streak(days: &[u64]) -> usize {
    let days = days.strip_suffix(&[0]).unwrap_or(days);
    days.iter().rev().take_while(|count| **count > 0).count()
}

/// The same days as the chart reads them, each of one part.
fn days(tally: &Tally) -> Summary {
    let sum = |turns| Sum { turns, ..Sum::default() };
    let days = tally.edges.iter().zip(&tally.buckets).map(|(at, count)| (*at, vec![sum(*count)], sum(*count)));
    Summary { days: days.collect(), ..Summary::default() }
}

impl Words {
    fn cracks(&self, count: u64) -> String {
        let (said, many) = (self.measured(Measure::Turns, count as f64), if count == 1 { "" } else { "s" });
        self.either(format!("{said} crack{many}"), format!("{said} coup{many}"))
    }

    fn cracks_in(&self, count: u64, days: usize) -> String {
        let (said, many) = (self.measured(Measure::Turns, count as f64), if count == 1 { "" } else { "s" });
        self.either(format!("{said} crack{many} in {days} days"), format!("{said} coup{many} de fouet en {days} jours"))
    }

    /// Those that no conversation had.
    fn astray(&self, count: u64) -> String {
        let said = self.cracks(count);
        self.either(format!("{said} with no conversation open"), format!("{said} sans conversation ouverte"))
    }

    fn cracked(&self, at: Time) -> String {
        let ago = self.ago(at);
        // The last minute and yesterday have a name.
        match (ago.starts_with(|first: char| first.is_ascii_digit()), self.french) {
            (true, false) => format!("last {ago} ago"),
            (true, true) => format!("dernier il y a {ago}"),
            (false, false) => format!("last just {ago}"),
            (false, true) => format!("dernier {ago}"),
        }
    }

    fn days(&self, days: usize) -> String {
        let many = if days == 1 { "" } else { "s" };
        self.either(format!("{days} day{many}"), format!("{days} jour{many}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{best, streak, whole};
    use crate::app::HOME;
    use api::{Time, whips::Tally};
    use serde_json::json;

    #[test]
    fn a_streak_is_not_lost_before_the_day_is_over() {
        assert_eq!([&[1, 0, 2, 3][..], &[1, 2, 3, 0], &[4, 0, 0], &[0], &[]].map(streak), [2, 3, 0, 0, 0]);
    }

    #[test]
    fn the_best_day_is_the_last_of_equals() {
        let of = |days: [u64; 3]| {
            serde_json::from_value::<Tally>(json!({
                "edges": [0, 10, 20, 30], "buckets": days, "total": 0, "unattributed": 0, "threads": [], "models": [],
                "allTime": 0, "lastAt": null,
            }))
            .expect("a tally")
        };
        assert_eq!(best(&of([5, 5, 1])), Some((Time(10), 5)));
        assert_eq!(best(&of([0, 0, 0])), None);
        let (one, other) = (of([5, 0, 1]), of([0, 7, 1]));
        assert_eq!(whole(&[(HOME, &one), (HOME, &other)]).0.buckets, [5, 7, 2]);
    }
}
