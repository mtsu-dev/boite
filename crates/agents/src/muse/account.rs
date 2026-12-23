//! What Muse counts and offers: tokens, the plan's limits, models. And what its failures call for.

use super::{MAKER, Muse};
use crate::{
    Event, Failure, Out, Outcome,
    read::{list, text},
    rpc::Fault,
};
use api::{
    Time,
    accounts::{Limits, Window},
    providers::{Choice, Efforts, Model},
    turns::Usage,
};
use serde_json::Value;

/// The efforts of a model that does not say.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

impl Muse {
    /// What one request used. Its input counts what the cache had of it.
    pub(super) fn usage(&mut self, told: &Value, out: &mut Out) {
        let count = |name: &str| told["usage"][name].as_u64().unwrap_or_default();
        let (read, written) = (count("cacheReadTokens"), count("cacheWriteTokens"));
        let used = &mut self.turn.used;
        *used = Usage {
            input_tokens: used.input_tokens + count("inputTokens").saturating_sub(read + written),
            output_tokens: used.output_tokens + count("outputTokens"),
            cache_read_tokens: used.cache_read_tokens + read,
            cache_write_tokens: used.cache_write_tokens + written,
            ..Usage::default()
        };
        out.event(Event::Usage(*used));
        // It measures the window itself only when it knows its size.
        if let Some(tokens) = told["totalTokens"].as_u64().filter(|_| self.window.is_none()) {
            out.event(Event::Context { tokens, window: None });
        }
    }
}

pub(super) fn limits(seen: &Value) -> Limits {
    let window = |id: &str, seen: &Value| {
        let label = match seen["windowDurationMins"].as_u64() {
            Some(minutes) if id == "window" => format!("{} hours", minutes / 60),
            _ if id == "window" => "Current".into(),
            _ => "Weekly".into(),
        };
        Some(Window {
            id: id.into(),
            label,
            used_percent: seen["usedPercent"].as_f64()?.clamp(0.0, 100.0),
            resets_at: seen["resetsAtMs"].as_i64().map(Time),
            primary: None,
            outside_percent: None,
        })
    };
    let windows = ["window", "weekly"].into_iter().filter_map(|id| window(id, &seen[id])).collect();
    Limits { windows, ..Limits::default() }
}

/// Muse lists nothing until somebody is signed in. The model of the person's own settings is always there.
pub(super) fn models(listed: &Value) -> Vec<Model> {
    let listed = list(&listed["models"]);
    let is_shown = |row: &&Value| row["providerId"].is_null() || row["providerId"] == MAKER;
    let own = Model { id: "default".into(), name: "Muse default".into(), ..Model::default() };
    let mut models: Vec<Model> = [own].into_iter().chain(listed.filter(is_shown).map(model)).collect();
    models[0].default = !models.iter().any(|model| model.default);
    models
}

fn model(row: &Value) -> Model {
    let id = text(&row["modelId"]);
    let tiers = row["variants"].as_array().filter(|tiers| !tiers.is_empty());
    let tiers = tiers.map(|tiers| tiers.iter().filter_map(Value::as_str).collect()).unwrap_or(EFFORTS.to_vec());
    let default = [row["defaultReasoningEffort"].as_str(), Some("high"), tiers.first().copied()];
    let default = default.into_iter().flatten().find(|tier| tiers.contains(tier)).map(String::from);
    Model {
        name: name(&id, row["displayLabel"].as_str()),
        id,
        default: row["isDefault"] == true,
        effort: Some(Efforts { levels: tiers.into_iter().map(Choice::named).collect(), default }),
        ..Model::default()
    }
}

/// Its label, unless that is its id again: `muse-spark-1.3` is Muse Spark 1.3.
fn name(id: &str, label: Option<&str>) -> String {
    match label.map(str::trim).filter(|label| !label.is_empty() && *label != id) {
        Some(label) => label.into(),
        None if id.starts_with("muse-") => {
            id.split('-').map(|word| Choice::named(word).label).collect::<Vec<_>>().join(" ")
        }
        None => id.into(),
    }
}

/// What the failure of a turn calls for.
pub(super) fn failed(error: &Value, reason: &str) -> Outcome {
    let message = error["message"].as_str().unwrap_or(reason);
    let message = if message.is_empty() { "Muse failed the turn and gave no reason" } else { message };
    let (why, message) = if error["quota"].is_object() {
        (Failure::Limit { resets_at: error["quota"]["resetsAtMs"].as_i64() }, message.into())
    } else if error["kind"] == "authRequired" || message.contains("not logged in") {
        let advice = "Muse Code is not signed in: sign this account in from Providers";
        (Failure::SignedOut, format!("{advice} ({message})"))
    } else if error["retryable"] == true {
        (Failure::Busy, message.into())
    } else {
        (Failure::Other, message.into())
    };
    Outcome::Failed { why, message }
}

/// What a refused order calls for.
pub(super) fn refused(fault: &Fault) -> Outcome {
    let why = match fault.data["kind"].as_str() {
        Some("sessionNotFound" | "forkBoundaryInvalid") => Failure::Lost,
        _ if fault.data["retryable"] == true => Failure::Busy,
        _ => Failure::Other,
    };
    Outcome::Failed { why, message: format!("Muse refused: {}", fault.message) }
}
