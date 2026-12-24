//! What Codex counts and offers: tokens, models and skills. And what the person might say next.

use super::{Asked, Codex, Prediction, State};
use crate::{
    Event, Out, Outcome, cache,
    read::{list, string, text, words},
};
use api::{
    providers::{Choice, Efforts, Model},
    threads::{self, Breakdown},
    turns::Usage,
};
use serde_json::{Value, json};
use std::{array::from_fn, collections::BTreeMap, mem::take};

/// It lists its models a page at a time. More of them than this is no list any more.
const LISTED: usize = 1000;

/// Tokens as Codex counts them: the input, what of it the cache had, what of it the cache took, and the output.
pub(super) type Counts = [u64; 4];

pub(super) fn counts(usage: &Value) -> Counts {
    ["inputTokens", "cachedInputTokens", "cacheWriteInputTokens", "outputTokens"]
        .map(|key| usage[key].as_u64().unwrap_or_default())
}

fn used([input, read, written, output_tokens]: Counts) -> Usage {
    Usage {
        input_tokens: input.saturating_sub(read + written),
        output_tokens,
        cache_read_tokens: read,
        cache_write_tokens: written,
        ..Usage::default()
    }
}

impl Codex {
    /// Codex tells what the conversation used and what its last request did, sometimes twice.
    pub(super) fn usage(&mut self, params: &Value, is_current: bool, out: &mut Out) {
        let usage = &params["tokenUsage"];
        let (total, last) = (counts(&usage["total"]), counts(&usage["last"]));
        let before = self.total.replace(total).filter(|before| before.iter().zip(&total).all(|(old, new)| old <= new));
        let grown = before.map_or(last, |before| from_fn(|kind| total[kind] - before[kind]));
        if is_current {
            self.turn.used = from_fn(|kind| self.turn.used[kind] + grown[kind]);
            out.event(Event::Usage(used(self.turn.used)));
            if let Some(cached) = self.model().filter(|_| self.is_direct).and_then(cache::openai) {
                out.event(Event::Cached(Some(cached)));
            }
        } else if self.ended.is_some() && self.ended.as_deref() == params["turnId"].as_str() && grown != [0; 4] {
            out.event(Event::Late(used(grown)));
        }
        let [input, cache, _, output] = last;
        let is_request = last != Counts::default();
        let breakdown = is_request.then(|| Breakdown { input: input.saturating_sub(cache), cache, output });
        if let Some(tokens) = self.gauge.take(usage, params["turnId"].as_str()) {
            out.event(Event::Context { tokens, window: usage["modelContextWindow"].as_u64(), breakdown });
        }
    }

    pub(super) fn list_skills(&mut self, again: bool, out: &mut Out) {
        let which = json!({ "cwds": [self.session.cwd], "forceReload": again });
        self.skill_lists.0 += 1;
        self.rpc.ask(out, "skills/list", which, Asked::Skills(self.skill_lists.0));
    }

    /// The person's skills are the commands of the conversation. Codex may answer an older question last.
    pub(super) fn skills_listed(&mut self, which: u32, listed: Option<Value>, out: &mut Out) {
        if which != self.skill_lists.0 {
            return;
        }
        self.skill_lists.1 = which;
        // It could not read them again: those it had still stand.
        let Some(listed) = listed else { return };
        let folders = list(&listed["data"]);
        let skills = folders.flat_map(|folder| list(&folder["skills"]));
        let (mut commands, mut files) = (vec![], BTreeMap::new());
        for skill in skills.filter(|skill| skill["enabled"] != false) {
            let (name, path) = (text(&skill["name"]), words(&skill["path"]));
            // One that a menu cannot write is not in it.
            let is_word = !name.is_empty() && name.chars().all(|it| it.is_ascii_alphanumeric() || "_:-".contains(it));
            if is_word && !path.is_empty() && !files.contains_key(&name) {
                files.insert(name.clone(), path.into());
                let short =
                    [&skill["interface"]["shortDescription"], &skill["shortDescription"], &skill["description"]];
                let description = short.into_iter().map(words).find(|said| !said.is_empty()).map(String::from);
                commands.push(threads::Command { name, description, hint: None });
            }
        }
        self.skills = files;
        out.event(Event::Commands(commands));
    }

    pub(super) fn list_models(&mut self, after: Option<&str>, out: &mut Out) {
        let page = after.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        self.rpc.ask(out, "model/list", page, Asked::Models);
    }

    pub(super) fn models_listed(&mut self, listed: &Value, out: &mut Out) {
        self.models.extend(list(&listed["data"]).map(model));
        let hears = |model: &&Value| list(&model["inputModalities"]).any(|kind| kind == "audio");
        self.listeners.extend(list(&listed["data"]).filter(hears).map(|model| text(&model["id"])));
        match listed["nextCursor"].as_str() {
            Some(next) if self.models.len() < LISTED && list(&listed["data"]).next().is_some() => {
                self.list_models(Some(next), out);
            }
            _ => self.models_known(out),
        }
    }

    /// The list is whole, or as much of it as there will be.
    pub(super) fn models_known(&mut self, out: &mut Out) {
        if !self.models.is_empty() || self.session.look {
            out.event(Event::Models(take(&mut self.models)));
        }
    }

    /// Asks what the person might say next, which is no request of its own for the model.
    pub(super) fn predict(&mut self, outcome: &Outcome, turn: String, out: &mut Out) {
        if *outcome != Outcome::Done || !self.session.suggests || self.prediction == Prediction::Never {
            return;
        }
        let about = json!({ "threadId": self.thread, "sourceTurnId": turn });
        self.rpc.ask(out, "thread/prediction/request", about, Asked::Prediction);
        self.prediction = Prediction::After(turn);
    }

    pub(super) fn predicted(&mut self, told: &Value, out: &mut Out) {
        let is_it = matches!(&self.prediction, Prediction::After(turn) if told["sourceTurnId"] == **turn);
        if !is_it {
            return;
        }
        self.prediction = Prediction::None;
        let said = words(&told["result"]["text"]);
        // Somebody spoke already.
        if told["result"]["type"] == "completed" && !said.trim().is_empty() && self.state == State::Ready {
            out.event(Event::Suggestion(said.into()));
        }
    }
}

fn model(model: &Value) -> Model {
    let choices = |key: &str, id: &str| {
        let choice = |choice: &Value| {
            let named = Choice::named(choice.as_str().or(choice[id].as_str()).unwrap_or_default());
            let label = choice["name"].as_str().map_or(named.label, String::from);
            Choice { id: named.id, label, description: string(&choice["description"]) }
        };
        list(&model[key]).map(choice).collect::<Vec<_>>()
    };
    // An older Codex has the faster ones in a list of their own.
    let speeds = ["serviceTiers", "additionalSpeedTiers"].map(|key| faster(choices(key, "id")));
    let takes = |kind: &str| model["inputModalities"].as_array().map(|takes| takes.contains(&kind.into()));
    let levels = choices("supportedReasoningEfforts", "reasoningEffort");
    let default = string(&model["defaultReasoningEffort"]);
    Model {
        id: text(&model["id"]),
        name: text(&model["displayName"]),
        default: model["isDefault"] == true,
        effort: (!levels.is_empty()).then_some(Efforts { levels, default }),
        speeds: speeds.into_iter().find(|speeds| !speeds.is_empty()).unwrap_or_default(),
        images: takes("image").filter(|takes| !takes),
        media: takes("audio").filter(|takes| *takes).map(|_| "audio".into()).into_iter().collect(),
        ..Model::default()
    }
}

/// Without the usual one, which is no choice. `fast` is what `priority` was called.
fn faster(mut speeds: Vec<Choice>) -> Vec<Choice> {
    let is_renamed = speeds.iter().any(|speed| speed.id == "priority");
    speeds.retain(|speed| !matches!(&*speed.id, "default" | "standard") && !(is_renamed && speed.id == "fast"));
    speeds
}
