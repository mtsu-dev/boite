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
    Request, StatusCode,
    header::{ETAG, IF_NONE_MATCH, USER_AGENT},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    iter::successors,
    sync::Arc,
    time::Duration,
};

const SOURCE: &str = "https://models.dev/api.json";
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
    asked: Time,
    /// The models no table has, each worth one look.
    unknown: HashSet<String>,
}

/// The prices as they are known now.
pub fn known(app: &App) -> Arc<Table> {
    app.prices.0.lock().table.get_or_insert_with(|| Arc::new(Table::load(app))).clone()
}

/// The same, and the next ones may be on their way.
pub fn now(app: &'static App) -> Arc<Table> {
    let table = known(app);
    if table.at + DAY < Time::now() {
        look(app, &mut app.prices.0.lock(), table.clone());
    }
    table
}

/// A model has no price: it may be newer than the table.
pub fn missed(app: &'static App, table: &Arc<Table>, model: &str) {
    let mut state = app.prices.0.lock();
    if state.unknown.len() < 1000 && state.unknown.insert(model.into()) {
        look(app, &mut state, table.clone());
    }
}

fn look(app: &'static App, state: &mut State, known: Arc<Table>) {
    // A source that is away is not asked again and again.
    if state.asked + HOUR > Time::now() || policy::forbids(Rule::ModelPrices) {
        return;
    }
    state.asked = Time::now();
    tokio::spawn(async move {
        match fetch(&known).await {
            Ok(table) => {
                let text = serde_json::to_string(&table).expect("a table serialises");
                if let Err(error) = write_whole(&app.dir.join(KEPT), text) {
                    log!("prices: could not be kept: {error}");
                }
                app.prices.0.lock().table = Some(Arc::new(table.with_shipped()));
            }
            Err(error) => log!("prices: {error:#}"),
        }
    });
}

async fn fetch(known: &Table) -> anyhow::Result<Table> {
    let mut request = Request::get(SOURCE).header(USER_AGENT, "boite");
    if let Some(tag) = &known.tag {
        request = request.header(IF_NONE_MATCH, tag);
    }
    let answer = web::send(request.body(vec![])?).await?;
    if answer.status() == StatusCode::NOT_MODIFIED {
        return Ok(Table { at: Time::now(), ..known.clone() });
    }
    ensure!(answer.status().is_success(), "{SOURCE} answers {}", answer.status());
    let tag = answer.headers().get(ETAG).and_then(|tag| tag.to_str().ok()).map(Into::into);
    Ok(Table { source: SOURCE.into(), at: Time::now(), tag, models: reduce(answer.body())? })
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
            ensure!(place > 1, "{SOURCE} says nothing of {maker}");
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

    /// What a use of a model costs, and at which price.
    pub fn cost(&self, model: &str, usage: &Usage) -> Option<(f64, Price)> {
        let (name, &(input, output, read, write)) = self.find(model)?;
        // Without a price of its own, the cache is no cheaper than the rest.
        let mut rates = Rates { input, output, cache_read: read.unwrap_or(input), cache_write: write.unwrap_or(input) };
        // Anthropic lists what a write for five minutes costs. One for an hour costs twice the input.
        let long = if name.starts_with("claude-") { usage.cache_write_hour_tokens.unwrap_or(0) } else { 0 };
        let cost = usage.input_tokens as f64 * rates.input
            + usage.output_tokens as f64 * rates.output
            + usage.cache_read_tokens as f64 * rates.cache_read
            + usage.cache_write_tokens.saturating_sub(long) as f64 * rates.cache_write
            + long as f64 * input * 2.0;
        if long * 2 > usage.cache_write_tokens {
            rates.cache_write = input * 2.0;
        }
        Some((cost / 1e6, Price { model: name.into(), rates }))
    }

    /// Agents add things to the name of a model: who sells it, the size of its window, a date, an effort.
    fn find(&self, model: &str) -> Option<(&str, &Rate)> {
        let name = model.trim().to_lowercase();
        let name = name.split('[').next()?.rsplit('/').next()?.split('@').next()?;
        let sellers = ["anthropic.", "openai.", "google.", "xai.", "meta."];
        let name = sellers.iter().find_map(|seller| name.strip_prefix(seller)).unwrap_or(name);
        let found = successors(Some(name), |name| shorter(name)).find_map(|name| self.models.get_key_value(name))?;
        Some((found.0, found.1))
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
            assert_eq!(table.find(name).map(|(found, _)| found), model, "{name}");
        }
    }

    #[test]
    fn what_is_kept_for_an_hour_costs_twice_the_input() {
        let usage = Usage { input_tokens: 1_000_000, output_tokens: 1_000_000, ..Usage::default() };
        let cached = Usage { cache_read_tokens: 1_000_000, cache_write_tokens: 1_000_000, ..Usage::default() };
        let long = Usage { cache_write_hour_tokens: Some(1_000_000), ..cached };
        let cost = |usage| Table::shipped().cost("claude-opus-5-5", &usage).unwrap();
        assert_eq!([usage, cached, long].map(|usage| cost(usage).0), [24.0, 5.2, 8.2]);
        assert_eq!([cached, long].map(|usage| cost(usage).1.rates.cache_write), [5.0, 8.0]);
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
