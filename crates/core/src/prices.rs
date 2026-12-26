//! What the models cost at their public prices, in dollars for a million tokens.
//!
//! Every build comes with a table (`scripts/model-rates.ts` makes it). A core that has to say what something cost looks
//! for what changed since at models.dev, once a day at most, and keeps that in its folder. Nobody waits for it.

use crate::{App, disk::write_whole, error::log, policy, web};
use anyhow::{Context, ensure};
use api::{
    Time,
    policy::Rule,
    turns::Usage,
    usage::{Origin, Price, Pricing, Rates},
};
use hyper::{
    Request, StatusCode, Uri,
    header::{ETAG, IF_NONE_MATCH, USER_AGENT},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, fs,
    iter::successors,
    sync::{Arc, LazyLock},
    time::Duration,
};

/// Where the list is. `None` when this machine was told to fetch none.
static SOURCE: LazyLock<Option<String>> = LazyLock::new(|| {
    let Ok(named) = env::var("BOITE_MODEL_PRICES_URL") else { return Some("https://models.dev/api.json".into()) };
    let address = named.parse::<Uri>().ok().filter(|at| matches!(at.scheme_str(), Some("https" | "http")));
    if address.is_none() && !named.is_empty() {
        log!("BOITE_MODEL_PRICES_URL is not an http(s) URL: model prices are not fetched");
    }
    address.map(|_| named)
});
const SHIPPED: &str = include_str!("prices.json");
/// In the data folder: the last list that was fetched, reduced.
const KEPT: &str = "prices.json";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);
/// Who makes models, as the source calls them. Two that list the same one sell it: the first here made it.
const MAKERS: [&str; 11] =
    ["anthropic", "openai", "google", "xai", "deepseek", "moonshotai", "zai", "minimax", "mistral", "alibaba", "meta"];
/// Older models are none that an agent works with.
const SINCE: &str = "2025-01-01";

/// Input, output, what the cache gives back, what is written to it.
type Rate = (f64, f64, Option<f64>, Option<f64>);

/// The public price of a model, and the name that it is under.
#[derive(Clone, Copy)]
pub struct Quote<'a>(&'a str, Rate);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Table {
    source: String,
    at: Time,
    /// What the source calls this version of its list. The one of the build has none.
    #[serde(default)]
    tag: Option<String>,
    models: BTreeMap<String, Rate>,
}

#[derive(Default)]
pub struct Prices(Mutex<State>);

#[derive(Default)]
struct State {
    table: Option<Arc<Table>>,
    is_looking: bool,
    /// When the source last gave nothing, and when a model without a price last had it asked.
    failed: Time,
    asked: Time,
    /// The models no table has, each worth one look.
    unknown: HashSet<String>,
}

impl State {
    /// A source that is away is not asked again and again.
    fn may_look(&self, now: Time) -> bool {
        !self.is_looking && self.failed + HOUR <= now
    }

    /// Whether a model without a price is worth a look now. Any other time, it stays so.
    fn is_worth(&mut self, model: &str, now: Time) -> bool {
        let is_named = !["", "default"].contains(&model);
        let is_worth = is_named
            && self.may_look(now)
            && self.asked + HOUR <= now
            && self.unknown.len() < 1000
            && self.unknown.insert(model.into());
        if is_worth {
            self.asked = now;
        }
        is_worth
    }
}

/// The prices as they are known now.
pub fn known(app: &App) -> Arc<Table> {
    app.prices.0.lock().table.get_or_insert_with(|| Arc::new(Table::load(app))).clone()
}

/// The same, and the next ones may be on their way.
pub fn now(app: &'static App) -> Arc<Table> {
    let table = known(app);
    let mut state = app.prices.0.lock();
    if table.at + DAY < Time::now() && state.may_look(Time::now()) {
        look(app, &mut state, table.clone());
    }
    table
}

/// A model has no price: it may be newer than the table.
pub fn missed(app: &'static App, table: &Arc<Table>, model: &str) {
    let mut state = app.prices.0.lock();
    if !policy::forbids(Rule::ModelPrices) && state.is_worth(model, Time::now()) {
        look(app, &mut state, table.clone());
    }
}

fn look(app: &'static App, state: &mut State, known: Arc<Table>) {
    let Some(source) = SOURCE.as_deref().filter(|_| !policy::forbids(Rule::ModelPrices)) else { return };
    state.is_looking = true;
    host::task::spawn(async move {
        let fetched = fetch(source, &known).await;
        let mut state = app.prices.0.lock();
        state.is_looking = false;
        match fetched {
            Ok(table) => {
                let text = serde_json::to_string(&table).expect("a table serialises");
                if let Err(error) = write_whole(&app.dir.join(KEPT), text) {
                    log!("prices: could not be kept: {error}");
                }
                log!(Info, "prices: those of {} models, from {source}", table.models.len());
                (state.table, state.failed) = (Some(Arc::new(table.with_shipped())), Time::default());
            }
            Err(error) => {
                log!("prices: {error:#}");
                state.failed = Time::now();
            }
        }
    });
}

async fn fetch(source: &str, known: &Table) -> anyhow::Result<Table> {
    let mut request = Request::get(source).header(USER_AGENT, "boite");
    if let Some(tag) = known.tag.as_ref().filter(|_| known.source == source) {
        request = request.header(IF_NONE_MATCH, tag);
    }
    let answer = web::send(request.body(vec![])?).await?;
    if answer.status() == StatusCode::NOT_MODIFIED {
        return Ok(Table { at: Time::now(), ..known.clone() });
    }
    ensure!(answer.status().is_success(), "{source} answers {}", answer.status());
    let tag = answer.headers().get(ETAG).and_then(|tag| tag.to_str().ok()).map(Into::into);
    let (models, shipped) = (reduce(answer.body())?, Table::shipped().models);
    let there = shipped.keys().filter(|name| models.contains_key(*name)).count();
    ensure!(there * 2 >= shipped.len(), "{source} has only {there} of the {} models of this build", shipped.len());
    Ok(Table { source: source.into(), at: Time::now(), tag, models })
}

/// What is worth keeping of the whole list, which has every seller of every model.
fn reduce(list: &[u8]) -> anyhow::Result<BTreeMap<String, Rate>> {
    #[derive(Deserialize)]
    struct Maker {
        models: BTreeMap<String, Model>,
    }
    #[derive(Deserialize)]
    struct Model {
        #[serde(default)]
        release_date: String,
        #[serde(default)]
        modalities: Modalities,
        cost: Option<Cost>,
    }
    #[derive(Default, Deserialize)]
    struct Modalities {
        output: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Cost {
        input: f64,
        output: f64,
        cache_read: Option<f64>,
        cache_write: Option<f64>,
    }
    let list: HashMap<&str, &RawValue> = serde_json::from_slice(list).context("this is no list of models")?;
    let mut models = BTreeMap::new();
    for (place, maker) in MAKERS.iter().enumerate() {
        // The first two are always there, or it is something else that answered.
        let Some(maker) = list.get(maker) else {
            ensure!(place > 1, "the list says nothing of {maker}");
            continue;
        };
        for (name, model) in serde_json::from_str::<Maker>(maker.get()).context("another shape of list")?.models {
            let Some(Cost { input, output, cache_read, cache_write }) = model.cost else { continue };
            // Anybody serves a model whose size is in its name, each at a price of its own.
            let is_open =
                name.split('-').any(|part| part.strip_suffix('b').is_some_and(|size| size.parse::<f32>().is_ok()));
            if model.modalities.output == ["text"] && *model.release_date >= *SINCE && input + output > 0.0 && !is_open
            {
                models.entry(name.to_lowercase()).or_insert((input, output, cache_read, cache_write));
            }
        }
    }
    Ok(models)
}

impl Table {
    pub fn shipped() -> Self {
        serde_json::from_str(SHIPPED).expect("a test reads it")
    }

    fn load(app: &App) -> Self {
        let kept = fs::read(app.dir.join(KEPT)).ok();
        let kept = kept.and_then(|text| serde_json::from_slice::<Self>(&text).ok());
        // A build can be newer than what the one before it had found.
        kept.filter(Self::is_live).map_or_else(Self::shipped, Self::with_shipped)
    }

    fn is_live(&self) -> bool {
        self.at > Self::shipped().at
    }

    /// A list that lost a model takes nothing from what this build knows.
    fn with_shipped(mut self) -> Self {
        for (name, rate) in Self::shipped().models {
            self.models.entry(name).or_insert(rate);
        }
        self
    }

    pub fn pricing(&self) -> Pricing {
        let origin = if self.is_live() { Origin::Live } else { Origin::Bundled };
        Pricing { origin, source: self.source.clone(), updated_at: self.at, models: self.models.len() }
    }

    /// Agents add things to the name of a model: who sells it, the size of its window, a date, an effort.
    pub fn quote(&self, model: &str) -> Option<Quote<'_>> {
        let name = model.trim().to_lowercase();
        let name = name.split('[').next()?.rsplit('/').next()?.split('@').next()?;
        let sellers = ["anthropic.", "openai.", "google.", "xai.", "meta."];
        let name = sellers.iter().find_map(|seller| name.strip_prefix(seller)).unwrap_or(name);
        let found = successors(Some(name), |name| shorter(name)).find_map(|name| self.models.get_key_value(name))?;
        Some(Quote(found.0, *found.1))
    }
}

impl Quote<'_> {
    /// What a use costs.
    pub fn cost(&self, usage: &Usage) -> f64 {
        let (long, rates) = (self.long(usage), self.rates());
        let cost = usage.input_tokens as f64 * rates.input
            + usage.output_tokens as f64 * rates.output
            + usage.cache_read_tokens as f64 * rates.cache_read
            + usage.cache_write_tokens.saturating_sub(long) as f64 * rates.cache_write
            + long as f64 * rates.input * 2.0;
        cost / 1e6
    }

    /// The price of a use, with that of most of what it wrote.
    pub fn price(&self, usage: &Usage) -> Price {
        let mut rates = self.rates();
        if self.long(usage) * 2 > usage.cache_write_tokens {
            rates.cache_write = rates.input * 2.0;
        }
        Price { model: self.0.into(), rates }
    }

    /// Anthropic lists what a write for five minutes costs. One for an hour costs twice the input.
    fn long(&self, usage: &Usage) -> u64 {
        if self.0.starts_with("claude-") { usage.cache_write_hour_tokens.unwrap_or(0) } else { 0 }
    }

    /// Without a price of its own, the cache is no cheaper than the rest.
    fn rates(&self) -> Rates {
        let (input, output, read, write) = self.1;
        Rates { input, output, cache_read: read.unwrap_or(input), cache_write: write.unwrap_or(input) }
    }
}

/// The name without the last thing that was added to it.
fn shorter(name: &str) -> Option<&str> {
    const ADDED: [&str; 7] = ["-minimal", "-low", "-medium", "-high", "-xhigh", "-max", "-codex"];
    // `-20260922` or `-2026-09-22`.
    let undated = |long: usize| {
        let (rest, date) = name.split_at_checked(name.len().checked_sub(long)?)?;
        let digits = date.strip_prefix('-')?.replace('-', "");
        (digits.len() == 8 && digits.parse::<u32>().is_ok()).then_some(rest)
    };
    ADDED.iter().find_map(|added| name.strip_suffix(added)).or_else(|| undated(9)).or_else(|| undated(11))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_found_under_all_its_names() {
        let table = Table::shipped();
        for (name, model) in [
            ("claude-haiku-4-5", Some("claude-haiku-4-5")),
            ("claude-haiku-4-5-20251001", Some("claude-haiku-4-5")),
            ("Claude/claude-opus-5-5[1m]", Some("claude-opus-5-5")),
            ("anthropic.claude-opus-5-5@20260922", Some("claude-opus-5-5")),
            ("claude-opus-5-5-2026-09-22", Some("claude-opus-5-5")),
            ("claude-opus-5-5-xhigh", Some("claude-opus-5-5")),
            ("default", None),
            ("", None),
        ] {
            assert_eq!(table.quote(name).map(|found| found.0), model, "{name}");
        }
    }

    #[test]
    fn what_is_kept_for_an_hour_costs_twice_the_input() {
        let usage = Usage { input_tokens: 1_000_000, output_tokens: 1_000_000, ..Usage::default() };
        let cached = Usage { cache_read_tokens: 1_000_000, cache_write_tokens: 1_000_000, ..Usage::default() };
        let long = Usage { cache_write_hour_tokens: Some(1_000_000), ..cached };
        let table = Table::shipped();
        let quote = table.quote("claude-opus-5-5").unwrap();
        assert_eq!([usage, cached, long].map(|usage| quote.cost(&usage)), [24.0, 5.2, 8.2]);
        assert_eq!([cached, long].map(|usage| quote.price(&usage).rates.cache_write), [5.0, 8.0]);
    }

    #[test]
    fn a_model_without_a_price_is_worth_one_look() {
        let (mut state, now) = (State::default(), Time::now());
        assert!(!state.is_worth("default", now) && !state.is_worth("", now));
        assert!(state.is_worth("new", now));
        // What comes too soon is worth one later.
        assert!(!state.is_worth("newer", now + HOUR / 2) && state.is_worth("newer", now + HOUR));
        assert!(!state.is_worth("new", now + HOUR * 3), "it was looked for");
        state.failed = now + HOUR * 3;
        assert!(!state.is_worth("newest", now + HOUR * 3) && !state.may_look(now + HOUR * 3));
        assert!(state.is_worth("newest", now + HOUR * 4));
    }

    #[test]
    fn a_list_is_reduced_to_what_its_makers_sell() {
        let model = |date: &str, output: &str, cost: &str| {
            format!(r#"{{"release_date":"{date}","modalities":{{"output":["{output}"]}},"cost":{cost},"more":1}}"#)
        };
        let good = model("2026-01-01", "text", r#"{"input":2,"output":4,"cache_read":0.5}"#);
        let dear = model("2026-01-01", "text", r#"{"input":9,"output":9}"#);
        let (old, image) = (model("2024-01-01", "text", r#"{"input":1,"output":1}"#), dear.replace("text", "image"));
        let free = model("2026-01-01", "text", r#"{"input":0,"output":0}"#);
        let list = format!(
            r#"{{"some-shop":{{"models":3}},"alibaba":{{"models":{{"one":{dear}}}}},"openai":{{"models":{{}}}},
                "anthropic":{{"models":{{"One":{good},"old":{old},"image":{image},"free":{free},"open-14b":{good}}}}}}}"#
        );
        assert_eq!(reduce(list.as_bytes()).unwrap(), BTreeMap::from([("one".into(), (2.0, 4.0, Some(0.5), None))]));
        assert!(reduce(br#"{"openai":{"models":{}}}"#).is_err());
    }
}
