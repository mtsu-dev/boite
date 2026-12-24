//! The models of pi: a pair of who serves one and its name there, which may both hold a `/`.

use super::{args::value, launch::LEVELS};
use crate::{
    Session,
    read::{list, words},
};
use api::providers::{Choice, Efforts, Model};
use serde_json::Value;

/// A model as pi names it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pair {
    pub provider: String,
    #[serde(rename = "modelId")]
    pub id: String,
}

impl Pair {
    /// Of a model as pi describes it.
    pub fn of(model: &Value) -> Option<Self> {
        let (provider, id) = (words(&model["provider"]), words(&model["id"]));
        (!provider.is_empty() && !id.is_empty()).then(|| Self { provider: provider.into(), id: id.into() })
    }

    pub fn is(&self, model: &Value) -> bool {
        model["provider"] == *self.provider && model["id"] == *self.id
    }

    pub fn name(&self) -> String {
        format!("{}/{}", self.provider, self.id)
    }

    /// What `text` names once `vendor` is known to serve it.
    pub fn served(vendor: &str, text: &str) -> Option<Self> {
        let id = text.strip_prefix(vendor)?.strip_prefix('/')?;
        Some(Self { provider: vendor.into(), id: id.into() })
    }

    /// What `text` names among `listed`. Two pairs can have one name: pi reads it as the longest provider.
    pub fn listed(listed: &[Self], text: &str) -> Option<Self> {
        listed.iter().filter(|pair| pair.name() == text).max_by_key(|pair| pair.provider.len()).cloned()
    }

    /// Whether the model of a conversation is among `listed`, of the one that is known to serve it.
    pub fn is_listed(listed: &[Self], session: &Session) -> bool {
        let Some(model) = session.asked_model() else { return false };
        match session.vendor.as_deref().and_then(|vendor| Self::served(vendor, model)) {
            Some(pair) => listed.contains(&pair),
            None => Self::listed(listed, model).is_some(),
        }
    }

    /// What `text` names where nothing else tells.
    pub fn guessed(text: &str) -> Option<Self> {
        let (provider, id) = text.split_once('/').filter(|(provider, id)| !provider.is_empty() && !id.is_empty())?;
        Some(Self { provider: provider.into(), id: id.into() })
    }
}

/// What Boite says of a model that pi runs all the same.
pub(super) const UNLISTED: &str = "does not list";
/// What pi says of one it does not run, as it ends.
const UNKNOWN: &str = "Use --list-models";

/// Whether pi, asked one question without its extensions, lacks the model that one of them brings, and could answer on
/// its own. Not where its arguments name the same provider: it would say the same again.
pub fn lacks_model(session: &Session, why: &str) -> bool {
    let Some(model) = session.asked_model() else { return false };
    let guessed = Pair::guessed(model).map(|pair| pair.provider);
    let Some(vendor) = session.vendor.clone().or(guessed) else { return false };
    let is_its_own = match value(&session.args, "--provider") {
        Some(named) => named.eq_ignore_ascii_case(&vendor),
        None => value(&session.args, "--model").is_some_and(|named| Pair::served(&vendor, named).is_some()),
    };
    why.contains(UNLISTED) || why.contains(UNKNOWN) && !is_its_own
}

/// Who serves a model of the catalog, which its name there tells: that of the [model](models) starts with it.
pub fn vendor(model: &Model) -> Option<&str> {
    let ends = model.id.match_indices('/').map(|(at, _)| &model.id[..at]).filter(|vendor| !vendor.is_empty());
    ends.filter(|vendor| vendor.len() + 1 < model.id.len())
        .find(|vendor| model.name.starts_with(&format!("{} / ", capital(vendor))))
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Every model pi lists. `current` is the one it runs, at a level.
pub fn models(listed: &Value, current: &Value, level: Option<&str>) -> Vec<Model> {
    let mut models: Vec<(usize, Model)> = vec![];
    for row in list(listed) {
        let Some(pair) = Pair::of(row) else { continue };
        let (id, length) = (pair.name(), pair.provider.len());
        if let Some(at) = models.iter().position(|(_, known)| known.id == id) {
            if models[at].0 >= length {
                continue;
            }
            models.remove(at);
        }
        let is_current = pair.is(current);
        let name = row["name"].as_str().unwrap_or(&pair.id);
        let model = Model {
            name: format!("{} / {name}", capital(&pair.provider)),
            id,
            default: is_current,
            effort: efforts(row, level.filter(|_| is_current)),
            images: (reads_images(row) == Some(false)).then_some(false),
            routes: (row["api"] == "pi-virtual").then_some(true),
            ..Model::default()
        };
        models.push((length, model));
    }
    models.into_iter().map(|(_, model)| model).collect()
}

/// `None` when pi does not say.
pub fn reads_images(model: &Value) -> Option<bool> {
    model["input"].as_array().map(|takes| takes.iter().any(|kind| kind == "image"))
}

fn efforts(model: &Value, current: Option<&str>) -> Option<Efforts> {
    let levels = levels(model);
    let default = current.filter(|current| levels.contains(current)).map(String::from);
    // One level is no choice.
    (levels.len() > 1).then(|| Efforts { levels: levels.into_iter().map(Choice::named).collect(), default })
}

/// The levels of a model, by the rule of pi itself: it says them only of the model it runs.
fn levels(model: &Value) -> Vec<&'static str> {
    if model["reasoning"] != true {
        return vec!["off"];
    }
    let mapped = &model["thinkingLevelMap"];
    let has = |level: &&str| match mapped.get(level) {
        Some(told) => !told.is_null(),
        None => !["xhigh", "max"].contains(level),
    };
    LEVELS.into_iter().filter(has).collect()
}

/// The level pi takes when it is asked for one: the next that the model has, or else the last before it.
pub fn bounded(model: &Value, level: &str) -> String {
    let Some(from) = LEVELS.iter().position(|known| *known == level).filter(|_| model["reasoning"].is_boolean()) else {
        return level.into();
    };
    let levels = levels(model);
    let next = LEVELS[from..].iter().find(|level| levels.contains(level));
    next.or(levels.last()).copied().unwrap_or("off").into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_model_says_who_serves_it_and_how_hard_it_thinks() {
        let listed = json!([
            { "provider": "gateway", "id": "team/base", "name": "Base", "input": ["text"] },
            { "provider": "gateway/team", "id": "base", "name": "Base", "input": ["text", "image"], "reasoning": true,
              "thinkingLevelMap": { "low": null, "max": "max" } },
            { "provider": "a", "id": "b", "reasoning": false, "api": "pi-virtual" },
        ]);
        let models = models(&listed, &listed[1], Some("high"));
        let shown: Vec<_> =
            models.iter().map(|model| (&*model.id, &*model.name, model.default, model.images)).collect();
        assert_eq!(shown, [("gateway/team/base", "Gateway/team / Base", true, None), ("a/b", "A / b", false, None),]);
        let efforts = models[0].effort.as_ref().unwrap();
        let levels: Vec<_> = efforts.levels.iter().map(|level| &*level.id).collect();
        assert_eq!(
            (levels, efforts.default.as_deref()),
            (vec!["off", "minimal", "medium", "high", "max"], Some("high"))
        );
        assert_eq!(models[1].routes, Some(true));
        let own = Model { id: "default".into(), name: "pi default".into(), ..Model::default() };
        assert_eq!([&models[0], &models[1], &own].map(vendor), [Some("gateway/team"), Some("a"), None]);
        let bounds = ["low", "xhigh", "max"].map(|level| bounded(&listed[1], level));
        assert_eq!(bounds, ["medium", "max", "max"]);
        assert_eq!(bounded(&listed[2], "high"), "off");
    }

    #[test]
    fn a_name_is_the_pair_that_pi_reads() {
        let pair = |provider: &str, id: &str| Pair { provider: provider.into(), id: id.into() };
        let listed = [pair("gateway", "team/base"), pair("gateway/team", "base")];
        assert_eq!(Pair::listed(&listed, "gateway/team/base"), Some(pair("gateway/team", "base")));
        assert_eq!(Pair::served("gateway", "gateway/team/base"), Some(pair("gateway", "team/base")));
        assert_eq!((Pair::guessed("a/b/c"), Pair::guessed("sonnet")), (Some(pair("a", "b/c")), None));
    }

    #[test]
    fn pi_answers_on_its_own_model_only_where_that_can_be_another() {
        let args = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect();
        let session = |own: &[&str]| Session { model: Some("a/b".into()), args: args(own), ..Session::default() };
        let unknown = "pi ended before it answered. Unknown provider \"a\". Use --list-models to see them.";
        assert!(lacks_model(&session(&[]), unknown) && lacks_model(&session(&["--model", "c/b"]), unknown));
        for own in [&["--provider", "A"][..], &["--model", "a/c"]] {
            assert!(!lacks_model(&session(own), unknown), "{own:?}");
            assert!(lacks_model(&session(own), "pi does not list a/b: its models changed"), "{own:?}");
        }
        assert!(!lacks_model(&session(&[]), "No API key found for a"));
        assert!(!lacks_model(&Session { model: None, ..session(&[]) }, unknown));
    }
}
