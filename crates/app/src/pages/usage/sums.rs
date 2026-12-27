//! What the days of a period add up to: by agent, by model and by day, in tokens, in dollars or in turns. The same sums
//! as `packages/ui/src/lib/usage.ts`.

use super::Measure;
use crate::{
    texts::Text,
    theme::{Theme, mix},
    words::Words,
};
use api::{
    Time,
    turns::Usage,
    usage::{Past, Price},
};
use chrono::{Days, Local, NaiveTime, TimeZone};
use egui::Color32;
use std::collections::BTreeMap;

const NO_PRICE: Text = Text("No price", "Aucun prix");
const NO_USAGE: Text = Text("Not reported", "Non rapporté");
/// The agents from the bottom of a column up, so that each keeps its place whatever a period shows. One that is not
/// here goes over them, by its name, and the one of the tests over all.
const ORDER: [&str; 11] =
    ["claude", "codex", "opencode", "opencode-v2", "grok", "antigravity", "pi", "muse", "dsh", "vibe", "hermes"];

/// Some turns, how many of them said what they used and what they cost, and what they used.
#[derive(Clone, Debug, Default)]
pub struct Sum {
    pub turns: u64,
    pub reported: u64,
    pub priced: u64,
    pub usage: Usage,
}

impl Sum {
    fn add(&mut self, row: &api::usage::Row) {
        self.turns += row.turns;
        self.reported += row.reported;
        self.priced += row.priced;
        let (sum, usage) = (&mut self.usage, &row.usage);
        sum.input_tokens += usage.input_tokens;
        sum.output_tokens += usage.output_tokens;
        sum.cache_read_tokens += usage.cache_read_tokens;
        sum.cache_write_tokens += usage.cache_write_tokens;
        if let Some(cost) = usage.cost_usd_equivalent {
            *sum.cost_usd_equivalent.get_or_insert_default() += cost;
        }
    }

    pub fn value(&self, measure: Measure) -> f64 {
        value(measure, self.turns, &self.usage)
    }

    /// How many turns the measure counts.
    pub fn counted(&self, measure: Measure) -> u64 {
        match measure {
            Measure::Tokens => self.reported,
            Measure::Cost => self.priced,
            Measure::Turns => self.turns,
        }
    }

    /// The value as it is said: what no turn told is not a zero.
    pub fn said(&self, words: &Words, measure: Measure) -> String {
        match measure {
            Measure::Cost if self.turns > 0 && self.priced == 0 => words.say(NO_PRICE).into(),
            Measure::Tokens if self.turns > 0 && self.reported == 0 => words.say(NO_USAGE).into(),
            _ => words.measured(measure, self.value(measure)),
        }
    }
}

pub fn tokens(usage: &Usage) -> u64 {
    usage.input_tokens + usage.output_tokens + usage.cache_read_tokens + usage.cache_write_tokens
}

pub fn value(measure: Measure, turns: u64, usage: &Usage) -> f64 {
    match measure {
        Measure::Tokens => tokens(usage) as f64,
        Measure::Cost => usage.cost_usd_equivalent.unwrap_or_default(),
        Measure::Turns => turns as f64,
    }
}

pub struct ModelSum {
    pub provider: String,
    pub model: Option<String>,
    pub price: Option<Price>,
    pub sum: Sum,
}

/// All that the page shows of a period, for one measure.
#[derive(Default)]
pub struct Summary {
    pub total: Sum,
    /// Those that had a turn, in the order of the columns.
    pub agents: Vec<(String, Sum)>,
    /// The sums of each day, by agent in the same order, then of the whole day.
    pub days: Vec<(Time, Vec<Sum>, Sum)>,
    pub models: Vec<ModelSum>,
}

impl Summary {
    /// The pasts of one or more machines, which have the same edges.
    pub fn of<'a>(pasts: impl Iterator<Item = &'a Past> + Clone, measure: Measure) -> Self {
        let rows = || pasts.clone().flat_map(|past| &past.rows);
        let edges = pasts.clone().next().map(|past| &*past.edges).unwrap_or_default();
        let mut agents: BTreeMap<(usize, &str), Sum> = BTreeMap::new();
        let mut models: BTreeMap<(&str, Option<&str>), ModelSum> = BTreeMap::new();
        let mut total = Sum::default();
        for row in rows() {
            total.add(row);
            agents.entry((place(&row.provider_id), &row.provider_id)).or_default().add(row);
            // An agent that another one started names its model after itself.
            let own = row.model.as_deref();
            let own = own.map(|own| own.strip_prefix(&format!("{}/", row.provider_id)).unwrap_or(own));
            let model = models.entry((&row.provider_id, own)).or_insert_with(|| ModelSum {
                provider: row.provider_id.clone(),
                model: own.map(Into::into),
                price: None,
                sum: Sum::default(),
            });
            model.sum.add(row);
            model.price = model.price.take().or(row.price.clone());
        }
        let keys: Vec<&str> = agents.keys().map(|(_, agent)| *agent).collect();
        let starts = edges.iter().take(edges.len().saturating_sub(1));
        let mut days: Vec<_> = starts.map(|at| (*at, vec![Sum::default(); keys.len()], Sum::default())).collect();
        for row in rows() {
            let agent = keys.iter().position(|agent| *agent == row.provider_id);
            if let (Some((_, by, all)), Some(agent)) = (days.get_mut(row.bucket), agent) {
                by[agent].add(row);
                all.add(row);
            }
        }
        let mut models: Vec<_> = models.into_values().collect();
        let rank = |one: &ModelSum| (one.sum.value(measure), one.sum.turns);
        models.sort_by(|one, other| rank(other).partial_cmp(&rank(one)).unwrap_or(std::cmp::Ordering::Equal));
        let agents = agents.into_iter().map(|((_, agent), sum)| (agent.into(), sum)).collect();
        Self { total, agents, days, models }
    }
}

fn place(agent: &str) -> usize {
    match ORDER.iter().position(|one| *one == agent) {
        Some(place) => place,
        None if agent == "echo" => ORDER.len() + 1,
        None => ORDER.len(),
    }
}

/// The midnights here that part the last days, today with them, and the one to come.
pub fn edges(days: u16) -> Vec<Time> {
    let today = Local::now().date_naive();
    let midnight = |back: i64| {
        let day = if back < 0 {
            today.checked_add_days(Days::new(back.unsigned_abs()))
        } else {
            today.checked_sub_days(Days::new(back.unsigned_abs()))
        };
        // Where a clock skips midnight, the day starts an hour later.
        let at = |hour| {
            let time = NaiveTime::from_hms_opt(hour, 0, 0)?;
            Local.from_local_datetime(&day?.and_time(time)).earliest()
        };
        at(0).or_else(|| at(1)).map(|at| Time(at.timestamp_millis()))
    };
    (-1..i64::from(days)).rev().filter_map(midnight).collect()
}

/// Marks on 1, 2 or 5, from zero to the first at or above the highest value.
pub fn ticks(peak: f64, least: f64) -> Vec<f64> {
    if peak <= 0.0 || !peak.is_finite() {
        return vec![0.0, least.max(1.0)];
    }
    let raw = peak / 4.0;
    let ten = 10_f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|one| one * ten).find(|step| *step >= raw);
    let step = step.unwrap_or(10.0 * ten).max(least);
    let count = ((peak / step - 1e-9).ceil() as usize).max(1);
    (0..=count).map(|nth| nth as f64 * step).collect()
}

/// The colour of an agent: near the one of its maker, or drawn from its id for one that Boite does not know.
pub fn colour(theme: &Theme, agent: &str) -> Color32 {
    let (light, strong) = if theme.is_dark() { (0.74, 0.13) } else { (0.60, 0.15) };
    let hue = match agent {
        "claude" => 42.0,
        "vibe" => 72.0,
        "antigravity" => return mix::hue(light + 0.06, strong, 100.0),
        "muse" => 140.0,
        "opencode" => 168.0,
        "opencode-v2" => 196.0,
        "hermes" => 222.0,
        "codex" => 252.0,
        "dsh" => 270.0,
        "grok" => 288.0,
        "pi" => 325.0,
        "echo" => return mix::hue(light, 0.02, 260.0),
        _ => {
            let sum = agent
                .encode_utf16()
                .fold(2_166_136_261_u32, |sum, unit| (sum ^ u32::from(unit)).wrapping_mul(16_777_619));
            (sum % 360) as f32
        }
    };
    mix::hue(light, strong, hue)
}

impl Words {
    pub fn measured(&self, measure: Measure, value: f64) -> String {
        match measure {
            Measure::Tokens => self.short(value.round() as u64),
            Measure::Turns => self.whole(value.round() as u64),
            Measure::Cost if value >= 10_000.0 => self.dollars(value / 1000.0, 1, "k"),
            Measure::Cost if value >= 1000.0 => self.dollars(value, 0, ""),
            Measure::Cost if value > 0.0 && value < 0.01 => self.dollars(value, 3, ""),
            Measure::Cost => self.dollars(value, 2, ""),
        }
    }

    /// The same beside an axis, with no zero after the comma.
    pub fn tick(&self, measure: Measure, value: f64) -> String {
        match measure {
            Measure::Cost if value >= 1000.0 => {
                self.dollars(value / 1000.0, 1, "k").replace(".0k", "k").replace(",0k", "k")
            }
            Measure::Cost => self.rate(value),
            _ => self.measured(measure, value),
        }
    }

    /// A price as it is listed: `$4`, `$0.2`, `$0.125`.
    pub fn rate(&self, value: f64) -> String {
        let places = (0..3).find(|places| {
            let ten = 10_f64.powi(*places);
            ((value * ten).round() / ten - value).abs() < 5e-7
        });
        self.dollars(value, places.unwrap_or(3) as usize, "")
    }

    fn dollars(&self, value: f64, places: usize, unit: &str) -> String {
        let value = format!("{value:.places$}");
        self.either(format!("${value}{unit}"), format!("{}{unit}\u{a0}$US", value.replace('.', ",")))
    }

    /// All the digits of a count, by three.
    fn whole(&self, count: u64) -> String {
        let digits = count.to_string();
        let parts: Vec<_> = digits.as_bytes().rchunks(3).rev().map(String::from_utf8_lossy).collect();
        parts.join(if self.french { "\u{202f}" } else { "," })
    }

    pub fn percent(&self, share: f64) -> String {
        let share = self.share(share * 100.0);
        self.either(format!("{share}%"), format!("{share}\u{a0}%"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Measure, Summary, edges, ticks};
    use crate::words::Words;
    use api::usage::Past;
    use serde_json::{Value, json};

    fn row(day: usize, agent: &str, model: &str, tokens: u64, cost: Value) -> Value {
        let priced = usize::from(!cost.is_null());
        json!({
            "bucket": day, "providerId": agent, "model": model, "turns": 1, "reported": 1, "priced": priced,
            "usage": {
                "inputTokens": tokens, "outputTokens": 0, "cacheReadTokens": 0, "cacheWriteTokens": 0,
                "costUsdEquivalent": cost,
            },
            "price": null,
        })
    }

    #[test]
    fn days_add_up_by_agent_and_by_model() {
        let used = json!({
            "inputTokens": 0, "outputTokens": 0, "cacheReadTokens": 0, "cacheWriteTokens": 0, "costUsdEquivalent": null,
        });
        let past: Past = serde_json::from_value(json!({
            "edges": [0, 10, 20],
            "rows": [
                row(0, "codex", "gpt-6", 100, json!(0.5)),
                row(1, "claude", "claude/claude-opus-5-6", 40, json!(1.0)),
                row(1, "claude", "claude-opus-5-6", 60, Value::Null),
                row(1, "zeta", "z", 7, Value::Null),
            ],
            "threads": [], "projects": [], "incognito": used,
            "pricing": {"origin": "bundled", "source": "models.dev", "updatedAt": 0, "models": 1},
        }))
        .expect("a past");
        let all = Summary::of([&past].into_iter(), Measure::Cost);
        assert_eq!(all.agents.iter().map(|(agent, _)| &**agent).collect::<Vec<_>>(), ["claude", "codex", "zeta"]);
        assert_eq!(all.models[0].model.as_deref(), Some("claude-opus-5-6"));
        assert_eq!((all.models[0].sum.turns, all.models[0].sum.priced), (2, 1));
        assert_eq!(all.days[1].2.value(Measure::Tokens), 107.0);
        assert_eq!(all.total.value(Measure::Cost), 1.5);
        assert_eq!(all.agents[2].1.said(Words::of("en"), Measure::Cost), "No price");
        // Two machines are one sum, day by day.
        let both = Summary::of([&past, &past].into_iter(), Measure::Cost);
        assert_eq!((both.total.turns, both.agents.len(), both.models.len(), both.days.len()), (8, 3, 3, 2));
        assert_eq!(both.days[1].2.value(Measure::Tokens), 214.0);
    }

    #[test]
    fn a_period_ends_at_the_midnight_to_come() {
        let days = edges(30);
        assert_eq!(days.len(), 31);
        assert!(days.windows(2).all(|two| two[0].0 < two[1].0));
        let now = api::Time::now().0;
        assert!(days[29].0 <= now && now < days[30].0);
    }

    #[test]
    fn values_are_said_as_a_person_reads_them() {
        let (english, french) = (Words::of("en"), Words::of("fr"));
        assert_eq!(ticks(7.0, 1.0), [0.0, 2.0, 4.0, 6.0, 8.0]);
        assert_eq!(ticks(2.0, 1.0), [0.0, 1.0, 2.0]);
        assert_eq!(english.measured(Measure::Turns, 12_345.0), "12,345");
        assert_eq!(french.measured(Measure::Cost, 113.234), "113,23\u{a0}$US");
        assert_eq!(english.measured(Measure::Cost, 0.004), "$0.004");
        assert_eq!([english.rate(4.0), english.rate(0.2), english.rate(0.125)], ["$4", "$0.2", "$0.125"]);
        assert_eq!(english.tick(Measure::Cost, 2000.0), "$2k");
    }
}
