//! The model that names the conversations: that of each, or one for all of them.

use crate::{app::Order, form::Form, store::Store, texts::Text, words::Words};
use api::{
    accounts::AccountStatus,
    providers::{Model, Provider},
};
use serde_json::{Value, json};

pub(super) const AUTO: Text = Text("Automatic", "Automatique");
const SMALL: Text = Text("small", "petit");

/// One that can write them: its agent, its id and its name, and whether it is the one that agent would take.
struct Writer<'a> {
    agent: &'a Provider,
    id: &'a str,
    name: &'a str,
    small: bool,
}

/// The one that is chosen, in words.
pub(super) fn chosen(words: &Words, store: &Store, model: &Value) -> String {
    let part = |name| model.get(name).and_then(Value::as_str);
    let Some((agent, id)) = part("providerId").zip(part("model")) else { return words.say(AUTO).into() };
    let known = store.provider(agent);
    let name = known.and_then(|agent| agent.models.iter().find(|model| model.id == id)).map_or(id, |model| &model.name);
    format!("{name} · {}", known.map_or(agent, |agent| &agent.short_name))
}

pub fn pick(form: &mut Form, name: &str) {
    let (words, store) = (form.view.set.words, form.view.store);
    let chosen = store.settings.get("titleModel").filter(|chosen| !chosen.is_null());
    let part = |name| chosen.and_then(|chosen| chosen.get(name)).and_then(Value::as_str);
    let chosen = part("providerId").zip(part("model"));
    let writers = writers(store, chosen);
    let said = |writer: &Writer| {
        let small = writer.small.then(|| words.say(SMALL));
        [Some(writer.name), Some(&*writer.agent.short_name), small]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let mut all = vec![(None, words.say(AUTO).to_string())];
    all.extend(writers.iter().enumerate().map(|(nth, writer)| (Some(nth), said(writer))));
    let mut at = writers.iter().position(|writer| chosen == Some((&*writer.agent.id, writer.id)));
    // Its agent may be gone, and what was chosen stays.
    if let Some((_, model)) = chosen.filter(|_| at.is_none()) {
        at = Some(writers.len());
        all.push((at, model.into()));
    }
    if let Some(to) = form.menu(name, "", &all, at) {
        let to = to.and_then(|nth| writers.get(nth));
        let to = to.map_or(Value::Null, |to| json!({ "providerId": to.agent.id, "model": to.id }));
        form.orders.push(Order::Set("titleModel", to));
    }
}

/// Of each agent that can and has an account: its small one first, then the others it lists, and the chosen one even
/// when it no longer does.
fn writers<'a>(store: &'a Store, chosen: Option<(&'a str, &'a str)>) -> Vec<Writer<'a>> {
    let signed =
        |agent: &&Provider| store.account(&agent.id).is_some_and(|account| account.status == AccountStatus::Ok);
    let agents = store.providers.iter().filter(|agent| agent.titles && agent.enabled && agent.available).filter(signed);
    agents
        .flat_map(|agent| {
            let small = small(agent);
            let chosen = chosen.filter(|(of, _)| *of == agent.id).map(|(_, model)| model);
            let listed = agent.models.iter().filter(|model| model.id != "default" && !model.legacy);
            let mut ids: Vec<&str> = small.into_iter().chain(chosen).chain(listed.map(|model| &*model.id)).collect();
            let mut seen = std::collections::HashSet::new();
            ids.retain(|id| seen.insert(*id));
            ids.into_iter().map(move |id| {
                let known = agent.models.iter().find(|model| model.id == id);
                Writer { agent, id, name: known.map_or(id, |model| &model.name), small: small == Some(id) }
            })
        })
        .collect()
}

/// The one its agent takes by itself, as the core chooses it: the newest of its smallest family, but for those that a
/// gateway resells under its route (`openrouter/...`).
fn small(agent: &Provider) -> Option<&str> {
    let (families, otherwise): (&[&str], _) = match &*agent.protocol {
        "claude-sdk" => (&["haiku"], "haiku"),
        "codex-appserver" => (&["luna", "mini"], "gpt-6-luna"),
        _ => return None,
    };
    let of = |family: &&str| {
        let is_one = |model: &&Model| !model.id.contains(['[', '/']) && model.id.split('-').any(|word| word == *family);
        agent.models.iter().filter(is_one).max_by_key(|model| version(&model.id))
    };
    Some(families.iter().find_map(of).map_or(otherwise, |model| &*model.id))
}

/// The numbers in the name of a model, but for the date of its release.
fn version(id: &str) -> Vec<u32> {
    let numbers = id.split(|letter: char| !letter.is_ascii_digit()).filter(|number| number.len() != 8);
    numbers.filter_map(|number| number.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resold_model_is_never_the_small_one() {
        let small_of = |protocol: &str, ids: &[&str]| {
            let models: Vec<Value> = ids.iter().map(|id| json!({ "id": id, "name": id })).collect();
            let agent = json!({
                "id": "agent", "name": "Agent", "shortName": "Agent", "protocol": protocol,
                "available": true, "enabled": true, "models": models
            });
            small(&serde_json::from_value(agent).unwrap()).map(String::from)
        };
        let resold = ["openrouter/anthropic/claude-haiku-5.5", "opencode_go/claude-haiku-5-5"];
        let own = ["claude-haiku-4-5-20251001", resold[0], resold[1]];
        assert_eq!(small_of("claude-sdk", &own).as_deref(), Some("claude-haiku-4-5-20251001"));
        assert_eq!(small_of("claude-sdk", &resold).as_deref(), Some("haiku"));
        assert_eq!(small_of("codex-appserver", &["openrouter/openai/gpt-7-luna"]).as_deref(), Some("gpt-6-luna"));
    }
}
