//! The models of Antigravity, which lists some with their effort in their name.
//!
//! `gemini-3.8-flash-low` and `-high` are one model with two levels, under the name they share. What a session can be
//! sent stays the names it listed: [`plan`] says which, and what is left to ask of the effort.

use api::providers::{Alias, Choice, Efforts, Model, resolve};
use std::collections::BTreeSet;

/// From the least effort to the most.
const LEVELS: [&str; 7] = ["minimal", "extra-low", "low", "medium", "high", "xhigh", "max"];

/// The model and the effort that a name says.
pub fn split(id: &str) -> Option<(&str, &'static str)> {
    let level = |level: &&'static str| Some((id.strip_suffix(*level)?.strip_suffix('-')?, *level));
    // `extra-low` ends like `low`.
    let found = ["extra-low"].iter().chain(&LEVELS).find_map(level)?;
    (!found.0.is_empty()).then_some(found)
}

struct Variant<'a> {
    model: &'a Model,
    family: &'a str,
    effort: &'static str,
}

fn variants(models: &[Model]) -> Vec<Variant<'_>> {
    let named = models.iter().filter_map(|model| Some((model, split(&model.id)?)));
    named.map(|(model, (family, effort))| Variant { model, family, effort }).collect()
}

/// Folds the names that say an effort into the model they are of, in the order of the agent. `old` are the names it had
/// before its session listed levels, and `preset` those that the agent marks as its choice.
pub fn catalog(listed: &[Model], old: &[Model], preset: &BTreeSet<String>) -> Vec<Model> {
    let known = |id: &str| listed.iter().find(|model| model.id == id);
    let (new, old) = (variants(listed), variants(old));
    let old: Vec<_> = old.into_iter().filter(|variant| known(&variant.model.id).is_none()).collect();
    let (mut models, mut done) = (vec![], BTreeSet::new());
    for model in listed {
        let own = split(&model.id)
            .filter(|(family, _)| known(family).is_some() || new.iter().filter(|it| it.family == *family).count() > 1);
        let family = own.map_or(&*model.id, |(family, _)| family);
        if !done.insert(family.to_string()) {
            continue;
        }
        let base = known(family);
        let scale: Vec<_> =
            base.and_then(|base| base.effort.as_ref()).map_or(vec![], |effort| effort.levels.iter().collect());
        let of_family = |variant: &&Variant| variant.family == family;
        let history = || old.iter().filter(of_family).filter(|_| base.is_some());
        if !scale.is_empty() {
            let has = |variant: &&Variant| scale.iter().any(|level| level.id == variant.effort);
            let (named, other): (Vec<_>, Vec<_>) = new.iter().filter(of_family).partition(has);
            let base = base.expect("it has a scale");
            let all: Vec<_> = named.into_iter().chain(history().filter(has)).collect();
            models.push(Model {
                default: base.default || all.iter().any(|it| it.model.default),
                aliases: aliases(base, &all),
                ..base.clone()
            });
            // A level that is not on the scale is a model of its own.
            models.extend(other.into_iter().map(|variant| variant.model.clone()));
            continue;
        }
        let all: Vec<_> = new.iter().filter(of_family).chain(history()).collect();
        models.push(if all.is_empty() { model.clone() } else { fold(family, &all, base, preset) });
    }
    models
}

fn aliases(base: &Model, variants: &[&Variant]) -> Vec<Alias> {
    let named = variants.iter().map(|it| Alias { id: it.model.id.clone(), effort: Some(it.effort.into()) });
    let mut aliases: Vec<Alias> = vec![];
    for alias in base.aliases.iter().cloned().chain(named) {
        match aliases.iter_mut().find(|known| known.id == alias.id) {
            Some(known) => *known = alias,
            None => aliases.push(alias),
        }
    }
    aliases
}

fn fold(family: &str, variants: &[&Variant], base: Option<&Model>, preset: &BTreeSet<String>) -> Model {
    let has = |level: &str| variants.iter().any(|variant| variant.effort == level);
    let levels: Vec<_> = LEVELS.into_iter().filter(|level| has(level)).map(Choice::named).collect();
    let marked = variants.iter().find(|it| preset.contains(&it.model.id)).map(|it| it.effort.to_string());
    let its_own =
        || variants.iter().find_map(|it| it.model.effort.as_ref()?.default.clone().filter(|level| has(level)));
    let usual = || ["medium", "high"].into_iter().find(|level| has(level)).map(String::from);
    let default = marked.or_else(its_own).or_else(usual).or_else(|| levels.first().map(|level| level.id.clone()));
    let bare = Model { id: family.into(), ..Model::default() };
    let base = base.unwrap_or(&bare);
    let name = if base.name.is_empty() || base.name == family { label(family, variants) } else { base.name.clone() };
    Model {
        name,
        default: base.default || variants.iter().any(|it| it.model.default),
        aliases: aliases(base, variants),
        effort: Some(Efforts { levels, default }),
        ..base.clone()
    }
}

/// `Gemini 3.8 Flash (Low)` and `Gemini 3.8 Flash (High)` are `Gemini 3.8 Flash`.
fn label(family: &str, variants: &[&Variant]) -> String {
    let named: Vec<_> = variants.iter().filter(|it| it.model.name != it.model.id).collect();
    if let Some(plain) = named.iter().find(|it| !it.model.name.trim_end().ends_with(')')) {
        return plain.model.name.clone();
    }
    let without = |it: &&&Variant| {
        let (name, level) = it.model.name.strip_suffix(')')?.rsplit_once('(')?;
        let level = level.to_lowercase().replace([' ', '_'], "-");
        let same = level == it.effort || it.effort == "xhigh" && level == "extra-high";
        Some(name.trim_end().to_string()).filter(|name| same && !name.is_empty())
    };
    let first = || named.first().map(|it| it.model.name.clone());
    named.iter().find_map(without).or_else(first).unwrap_or_else(|| family.into())
}

/// What to send for a choice: the name of a model, and the effort that still has to be asked for.
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub model: String,
    pub effort: Option<String>,
}

/// `values` are the names the session takes, and `on` the one it is on when it has levels of its own.
pub fn plan(
    catalog: &[Model],
    values: &[String],
    model: &str,
    effort: Option<&str>,
    on: Option<&str>,
) -> Result<Plan, String> {
    let found = resolve(catalog, model);
    let known = found.map(|(known, _)| known);
    let alias = found.and_then(|(_, alias)| alias);
    let has = |id: &str| values.iter().any(|value| value == id);
    let scale = known.and_then(|known| known.effort.as_ref()).filter(|effort| !effort.levels.is_empty());
    let own = split(model);
    let refuse = |level: &str, model: &str, levels: &[&str]| {
        let level = if level.is_empty() { "default" } else { level };
        Err(format!("thread.effort: Antigravity offers no {level} effort for {model}; expected {}", levels.join(", ")))
    };
    if let (Some((_, level)), true, None) = (own, has(model), alias) {
        // A model of its own, whatever its name looks like.
        return match effort {
            Some(effort) if scale.is_some() => Ok(Plan { model: model.into(), effort: Some(effort.into()) }),
            Some(effort) if effort != level => refuse(effort, model, &[level]),
            _ => Ok(Plan { model: model.into(), effort: None }),
        };
    }
    let family = known.map(|known| &*known.id).or(own.map(|(family, _)| family)).unwrap_or(model);
    let level = effort.or(alias.and_then(|alias| alias.effort.as_deref())).or(own.map(|(_, level)| level));
    let of = |value: &'_ String| split(value).filter(|(of, _)| *of == family).map(|(_, level)| level);
    let levels: Vec<_> = values.iter().filter_map(of).collect();
    if !has(family) && levels.is_empty() {
        return Err(format!("thread.model: Antigravity offers no model {model}"));
    }
    if has(family) {
        let on = on == Some(family);
        let native =
            on && level.is_some_and(|level| scale.is_some_and(|scale| scale.levels.iter().any(|it| it.id == level)));
        let baked = level.is_some_and(|level| levels.contains(&level));
        // The base can show levels, once it is chosen, that the list of models does not have.
        if native || !baked && (level.is_some() || on || levels.len() < 2) {
            return Ok(Plan { model: family.into(), effort: level.map(Into::into) });
        }
    }
    let usual = if has(family) || levels.len() != 1 {
        scale.and_then(|scale| scale.default.as_deref())
    } else {
        Some(levels[0])
    };
    let level = level.or(usual).unwrap_or_default();
    match levels.contains(&level) {
        true => Ok(Plan { model: format!("{family}-{level}"), effort: None }),
        false => refuse(level, family, &levels),
    }
}
