//! What a child runs on: what its parent does, unless its request names a profile or a few words of a model.

use super::{
    models::{UNREAD, known_with, label},
    spawn::Wanted,
};
use crate::{
    App,
    error::{Result, refuse},
    store::{Db, Document},
};
use api::{
    AccountId,
    providers::{Choice, tier},
    team::{CONVERSATION, Config, ModelChoice, Models},
    threads::Thread,
};

/// What a child runs on, and what its parent calls that.
pub struct Chosen {
    pub profile_id: String,
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
}

/// Finds what an agent wants its child to run on, and refuses what the owner does not allow.
pub async fn choose(app: &'static App, parent: &Thread, wanted: &Wanted) -> Result<Chosen> {
    let config = app.read(|view| Config::of(view, parent.id))?;
    let known = known_with(app, parent, wanted.model.as_deref()).await?;
    choose_among(&config, parent, wanted, &known)
}

/// What a conversation runs on that the agent of another starts: what that one does, unless it says otherwise. The
/// limits of subagents are not for those.
pub async fn choose_for(
    app: &'static App,
    from: &Thread,
    model: Option<String>,
    effort: Option<String>,
    speed: Option<String>,
) -> Result<Chosen> {
    let known = known_with(app, from, model.as_deref()).await?;
    choose_among(&Config::default(), from, &Wanted { model, effort, speed, ..Wanted::default() }, &known)
}

/// The same among the models of this machine, or of another one.
pub fn choose_among(config: &Config, parent: &Thread, wanted: &Wanted, known: &Models) -> Result<Chosen> {
    let mut chosen = route(config, parent, wanted, known)?;
    let model = chosen.model.clone();
    let choice = model.as_deref().and_then(|model| listed(known, &chosen.provider_id, model));
    if let Some(effort) = &wanted.effort {
        chosen.effort = Some(effort_of(choice.map(|(choice, _)| choice), model.as_deref(), effort.trim())?);
    }
    if !is_allowed(config, parent, wanted, &chosen, known) {
        let ids = config.profiles.iter().map(|profile| &*profile.id);
        let ids = [CONVERSATION].into_iter().chain(ids).collect::<Vec<_>>().join(", ");
        refuse!(
            "the owner limited subagents to this conversation's model and the profiles ({ids}); use an allowed model \
             and effort"
        );
    }
    if let Some(speed) = &wanted.speed {
        chosen.speed = Some(speed_of(choice.map(|(choice, _)| choice), &chosen, speed.trim(), known)?);
    }
    Ok(chosen)
}

/// The route that a conversation offers its children under this name.
pub fn profile(db: &Db, parent: &Thread, id: &str) -> Result<Chosen> {
    let wanted = Wanted { profile_id: Some(id.into()), ..Wanted::default() };
    route(&Config::of(db, parent.id)?, parent, &wanted, &Models::default())
}

/// The route of a request, before the effort and the speed it names.
pub fn route(config: &Config, parent: &Thread, wanted: &Wanted, known: &Models) -> Result<Chosen> {
    if let Some(model) = &wanted.model {
        let (choice, level) = named_by(known, &parent.provider_id, model)?;
        let own = || {
            let old = || choice.aliases.iter().find(|alias| Some(&alias.id) == parent.model.as_ref())?.effort.clone();
            parent.effort.clone().or_else(old).filter(|effort| choice.efforts.contains(effort))
        };
        let own = level.or_else(|| if choice.current { own() } else { None });
        return Ok(Chosen {
            profile_id: label(choice),
            provider_id: choice.provider_id.clone(),
            account_id: choice.account_id,
            model: Some(choice.model.clone()),
            effort: own.or_else(|| choice.default_effort.clone()),
            speed: None,
        });
    }
    if let Some(id) = &wanted.profile_id {
        if let Some(profile) = config.profiles.iter().find(|profile| profile.id == *id) {
            return Ok(Chosen {
                profile_id: id.clone(),
                provider_id: profile.provider_id.clone(),
                account_id: profile.account_id,
                model: Some(profile.model.clone()),
                effort: profile.effort.clone(),
                speed: None,
            });
        }
        if id != CONVERSATION {
            let ids = config.profiles.iter().map(|profile| &*profile.id).filter(|id| *id != CONVERSATION);
            refuse!("profileId: expected {}", [CONVERSATION].into_iter().chain(ids).collect::<Vec<_>>().join(", "));
        }
    }
    Ok(Chosen {
        profile_id: CONVERSATION.into(),
        provider_id: parent.provider_id.clone(),
        account_id: parent.account_id,
        model: parent.model.clone(),
        effort: parent.effort.clone(),
        speed: None,
    })
}

/// The model of a provider that has this name now, and how hard an older name of it says to think.
pub fn listed<'a>(known: &'a Models, provider: &str, model: &str) -> Option<(&'a ModelChoice, Option<&'a str>)> {
    let its = || known.all().filter(|choice| choice.provider_id == provider);
    let by_alias = |choice: &'a ModelChoice| {
        choice.aliases.iter().find(|alias| alias.id == model).map(|alias| (choice, alias.effort.as_deref()))
    };
    its().find(|choice| choice.model == model).map(|choice| (choice, None)).or_else(|| its().find_map(by_alias))
}

/// `provider/model`, then the name of a model, then an older name of one, then a part of one that only one has. An older
/// model has it only when no other does. Says too how hard to think, when the older name does.
pub fn named_by<'a>(known: &'a Models, own: &str, wanted: &str) -> Result<(&'a ModelChoice, Option<String>)> {
    let query = wanted.trim().to_lowercase();
    let is = |text: &str| text.to_lowercase() == query;
    if let Some(choice) = known.all().find(|choice| is(&label(choice))) {
        return Ok((choice, None));
    }
    let alias = |choice: &'a ModelChoice| {
        let full = |id: &str| format!("{}/{id}", choice.provider_id);
        choice.aliases.iter().find(|alias| is(&alias.id) || is(&full(&alias.id)))
    };
    let exact: Vec<_> = known.all().filter(|choice| is(&choice.model)).collect();
    let aliased =
        if exact.is_empty() { known.all().filter(|&choice| alias(choice).is_some()).collect() } else { vec![] };
    let named = !exact.is_empty() || !aliased.is_empty();
    let has = |text: &str| text.to_lowercase().contains(&query);
    let close = |choice: &&ModelChoice| has(&choice.name) || has(&label(choice));
    let part = |choices: &'a [ModelChoice]| choices.iter().filter(close).collect::<Vec<_>>();
    let found = [exact, aliased, part(&known.choices), part(&known.older)].into_iter().find(|found| !found.is_empty());
    let found = found.unwrap_or_default();
    let mut same = found.iter().filter(|choice| choice.provider_id == own);
    let one = match (&found[..], same.next(), same.next()) {
        ([], ..) => refuse!("model: no installed model matches \"{wanted}\"; run boite delegate models"),
        ([one], ..) => one,
        (_, Some(one), None) if named => one,
        _ => {
            let labels = found.iter().take(8).map(|choice| label(choice)).collect::<Vec<_>>().join(", ");
            refuse!("model: \"{wanted}\" matches {} models; name one of {labels}", found.len());
        }
    };
    let level = if is(&one.model) { None } else { alias(one).and_then(|alias| alias.effort.clone()) };
    Ok((one, level))
}

fn effort_of(choice: Option<&ModelChoice>, model: Option<&str>, wanted: &str) -> Result<String> {
    let Some(model) = model else {
        refuse!(
            "effort: this route runs on the provider's default model; name a model with --model to choose its reasoning"
        );
    };
    let Some(choice) = choice else { return Ok(wanted.into()) };
    if choice.efforts.is_empty() {
        refuse!("effort: {} offers no reasoning level; leave --effort out", label(choice));
    }
    if !choice.efforts.iter().any(|effort| effort == wanted) {
        refuse!(
            "effort: {}/{model} has no \"{wanted}\" level of reasoning effort; expected {}",
            choice.provider_id,
            choice.efforts.join(", ")
        );
    }
    Ok(wanted.into())
}

/// A tier by its id, by its name, or by both as a list shows them.
fn speed_of(choice: Option<&ModelChoice>, chosen: &Chosen, wanted: &str, known: &Models) -> Result<String> {
    let Some(model) = &chosen.model else {
        refuse!(
            "speed: this route runs on the provider's default model; name a model with --model to choose its speed"
        );
    };
    let (name, speeds) = (format!("{}/{model}", chosen.provider_id), choice.map_or(&[][..], |choice| &choice.speeds));
    let is_unread = known.unavailable.iter().any(|it| it.provider_id == chosen.provider_id && it.reason == UNREAD);
    if is_unread {
        refuse!("speed: the tiers of {name} are not read yet; list the delegation models and spawn again");
    }
    if speeds.is_empty() {
        refuse!("speed: {name} offers no speed tier; leave speed out");
    }
    let is_it = |text: &str| text.trim().eq_ignore_ascii_case(wanted);
    let by = |name: fn(&Choice) -> String| speeds.iter().find(|tier| is_it(&name(tier)));
    let found = by(|tier| tier.id.clone()).or_else(|| by(|tier| tier.label.clone())).or_else(|| by(Choice::shown));
    let found = found.or_else(|| tier(speeds, &wanted.to_ascii_lowercase()));
    let Some(tier) = found else {
        let known = speeds.iter().map(Choice::shown).collect::<Vec<_>>().join(", ");
        refuse!("speed: {name} has no \"{wanted}\" tier; expected {known}");
    };
    Ok(tier.id.clone())
}

/// Whether the owner lets a child run on this: on the model of its parent or that of a profile, however hard it thinks.
/// Only an older name of a model that says how hard holds a child to that.
fn is_allowed(config: &Config, parent: &Thread, wanted: &Wanted, chosen: &Chosen, known: &Models) -> bool {
    if config.any_model != Some(false) {
        return true;
    }
    let own = (CONVERSATION, &parent.provider_id, parent.model.as_ref(), &parent.effort);
    let of_profiles = config.profiles.iter().map(|it| (&*it.id, &it.provider_id, Some(&it.model), &it.effort));
    let is_named = |id: &str| wanted.model.is_some() || wanted.profile_id.as_deref().unwrap_or(CONVERSATION) == id;
    [own].into_iter().chain(of_profiles).filter(|(id, ..)| is_named(id)).any(|(_, provider, model, effort)| {
        let Some(model) = model else { return chosen.model.is_none() };
        let (now, level) = match listed(known, provider, model) {
            Some((choice, level)) => (&choice.model, level),
            None => (model, None),
        };
        // A profile keeps the name it was given.
        let is_it = chosen.model.as_ref().is_some_and(|chosen| chosen == now || chosen == model);
        let holds = level.is_none_or(|level| Some(effort.as_deref().unwrap_or(level)) == chosen.effort.as_deref());
        *provider == chosen.provider_id && is_it && (holds || wanted.model.is_none() && wanted.effort.is_none())
    })
}

#[cfg(test)]
mod tests {
    use super::{label, named_by};
    use api::{
        AccountId,
        providers::Alias,
        team::{ModelChoice, Models},
    };

    #[test]
    fn a_few_words_name_a_model_or_say_which_they_could_mean() {
        let choice = |provider: &str, model: &str, name: &str| ModelChoice {
            provider_id: provider.into(),
            provider_name: provider.into(),
            account_id: AccountId::new(),
            model: model.into(),
            name: name.into(),
            efforts: vec![],
            default_effort: None,
            speeds: vec![],
            aliases: vec![],
            media: vec![],
            current: false,
        };
        let low = Alias { id: "gpt-low".into(), effort: Some("low".into()) };
        let choices = vec![
            choice("claude", "opus", "Opus 5"),
            choice("claude", "sonnet", "Sonnet 5"),
            ModelChoice { aliases: vec![low], ..choice("codex", "gpt-6", "GPT 6") },
            choice("other", "sonnet", "Sonnet elsewhere"),
        ];
        let older = vec![choice("claude", "opus-4", "Opus 4"), choice("claude", "haiku-4", "Haiku 4")];
        let known = Models { any_model: true, choices, older, unavailable: vec![] };
        for (wanted, expected) in [
            ("OTHER/Sonnet", Ok("other/sonnet")),
            // Two have it: that of the parent wins.
            ("sonnet", Ok("claude/sonnet")),
            ("gpt", Ok("codex/gpt-6")),
            // A name it had, which says how hard it thinks.
            ("codex/GPT-low", Ok("codex/gpt-6 low")),
            ("gpt-low", Ok("codex/gpt-6 low")),
            ("5", Err("matches 2 models; name one of claude/opus, claude/sonnet")),
            // An older one, by its name or because nothing else has it.
            ("opus-4", Ok("claude/opus-4")),
            ("opu", Ok("claude/opus")),
            ("haiku", Ok("claude/haiku-4")),
            ("llama", Err("no installed model matches \"llama\"")),
        ] {
            let found = named_by(&known, "claude", wanted).map_err(|error| error.problem().message);
            let found = found.map(|(choice, level)| match level {
                Some(level) => format!("{} {level}", label(choice)),
                None => label(choice),
            });
            match (found, expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found, expected),
                (Err(why), Err(expected)) => assert!(why.contains(expected), "{wanted}: {why}"),
                (found, _) => panic!("{wanted}: {found:?}"),
            }
        }
    }
}
