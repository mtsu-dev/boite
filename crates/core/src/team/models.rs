//! What a child runs on: the models this machine has, and the one that a few words of an agent name.

use super::{far, spawn::Wanted};
use crate::{
    App,
    error::{Result, log, refuse},
    providers::{Provider, models},
    router::Ctx,
    store::{Db, Document, View},
};
use api::{
    AccountId,
    accounts::{Account, AccountStatus},
    providers::{Alias, resolve},
    team::{CONVERSATION, Config, ModelChoice, Models, ModelsParams, Profile, Unavailable},
    threads::Thread,
};
use futures_util::future::join_all;
use std::sync::Arc;

const UNREAD: &str = "models not read yet";

/// What a child runs on, and what its parent calls that.
pub struct Chosen {
    pub profile_id: String,
    pub provider_id: String,
    pub account_id: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
}

pub async fn list(ctx: Ctx, asked: ModelsParams) -> Result<Models> {
    if let Some(machine) = &asked.machine {
        return far::there::models(ctx.app, asked.thread_id, machine).await;
    }
    let parent = ctx.app.read(|view| view.get::<Thread>(asked.thread_id))?;
    read_unread(ctx.app, &parent, asked.refresh).await?;
    ctx.app.read(|view| catalog(view, &parent))
}

/// Everything a child could run on, by provider.
fn catalog(view: &View, parent: &Thread) -> Result<Models> {
    let any_model = Config::of(view, parent.parent_thread_id.unwrap_or(parent.id))?.any_model != Some(false);
    let mut known = Models { any_model, choices: vec![], older: vec![], unavailable: vec![] };
    for (provider, account) in providers(view, parent)? {
        let listed =
            account.as_ref().map(|account| models::offered(view, &provider, account.id)).transpose()?.flatten();
        let (Some(account), Some(listed)) = (&account, listed) else {
            let reason = if account.is_some() { UNREAD } else { "no logged-in account" };
            known.unavailable.push(Unavailable { provider_id: provider.id.clone(), reason: reason.into() });
            continue;
        };
        let own = parent.model.as_ref().filter(|_| parent.provider_id == provider.id);
        let own = own.and_then(|model| resolve(&listed, model)).map(|(model, _)| model.id.clone());
        for model in listed {
            let current = own.as_ref() == Some(&model.id);
            let group = if model.legacy { &mut known.older } else { &mut known.choices };
            let (efforts, default_effort) =
                model.effort.map(|effort| (effort.levels, effort.default)).unwrap_or_default();
            group.push(ModelChoice {
                provider_id: provider.id.clone(),
                provider_name: provider.name.clone(),
                account_id: account.id,
                model: model.id,
                name: model.name,
                efforts: efforts.into_iter().map(|level| level.id).collect(),
                default_effort,
                speeds: model.speeds,
                aliases: model.aliases,
                current,
            });
        }
    }
    Ok(known)
}

/// The agents of this machine, each with the account that a child would use: that of its parent if it can.
fn providers(view: &View, parent: &Thread) -> Result<Vec<(Arc<Provider>, Option<Account>)>> {
    let account = |provider: &Provider| {
        if provider.id == parent.provider_id {
            return view.find::<Account>(parent.account_id);
        }
        let found = view.rows::<Account>("WHERE provider = ?1 ORDER BY rowid", [&provider.id])?;
        Ok(found.into_iter().find(|account| account.status != AccountStatus::Unauthenticated))
    };
    view.app.providers.available().into_iter().map(|provider| Ok((provider.clone(), account(&provider)?))).collect()
}

/// Everything that a child of `parent` could run on. The agents that nobody asked yet are, unless it is `enough`.
pub async fn known(app: &'static App, parent: &Thread, enough: impl Fn(&Models) -> bool) -> Result<Models> {
    let known = app.read(|view| catalog(view, parent))?;
    if enough(&known) || !known.unavailable.iter().any(|provider| provider.reason == UNREAD) {
        return Ok(known);
    }
    read_unread(app, parent, false).await?;
    app.read(|view| catalog(view, parent))
}

/// Asks the agents whose models nobody knows yet. One that does not answer stays unknown.
async fn read_unread(app: &'static App, parent: &Thread, all: bool) -> Result<()> {
    let unread = app.read(|view| {
        let mut unread = vec![];
        for (provider, account) in providers(view, parent)? {
            if let Some(account) = account
                && (models::offered(view, &provider, account.id)?.is_none() || all && !models::are_named(&provider))
            {
                unread.push(account);
            }
        }
        Ok(unread)
    })?;
    for asked in join_all(unread.into_iter().map(|account| models::read(app, account, false))).await {
        if let Err(error) = asked {
            log!("models for a subagent: {}", error.problem().message);
        }
    }
    Ok(())
}

pub fn label(choice: &ModelChoice) -> String {
    format!("{}/{}", choice.provider_id, choice.model)
}

/// Finds what an agent wants its child to run on, and refuses what the owner does not allow.
pub async fn choose(app: &'static App, parent: &Thread, wanted: &Wanted) -> Result<Chosen> {
    let config = app.read(|view| Config::of(view, parent.id))?;
    choose_within(app, &config, parent, wanted).await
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
    choose_within(app, &Config::default(), from, &Wanted { model, effort, speed, ..Wanted::default() }).await
}

async fn choose_within(app: &'static App, config: &Config, parent: &Thread, wanted: &Wanted) -> Result<Chosen> {
    let wants =
        |known: &Models| wanted.model.as_deref().is_none_or(|model| pick(known, &parent.provider_id, model).is_ok());
    let known = known(app, parent, wants).await?;
    choose_among(config, parent, wanted, &known)
}

/// The same among the models of this machine, or of another one.
pub fn choose_among(config: &Config, parent: &Thread, wanted: &Wanted, known: &Models) -> Result<Chosen> {
    let mut chosen = route(config, parent, wanted, known)?;
    let model = chosen.model.clone();
    let (choice, level) = model.as_ref().and_then(|model| under(known, &chosen.provider_id, model)).unzip();
    // The name of the parent's own model may say its level, which the owner allowed with it.
    let level = level.flatten().and_then(|alias| alias.effort.clone());
    let mut allows = true;
    if let Some(effort) = &wanted.effort {
        let effort = Some(effort_of(choice, model.as_deref(), effort.trim())?);
        allows = level.is_none() || chosen.effort.take().or(level) == effort;
        chosen.effort = effort;
    }
    if let Some(speed) = &wanted.speed {
        chosen.speed = Some(speed_of(choice, &chosen, speed.trim())?);
    }
    allows = if wanted.model.is_some() { is_allowed(config, parent, &chosen, known) } else { allows };
    if config.any_model == Some(false) && !allows {
        let ids = config.profiles.iter().map(|profile| &*profile.id).collect::<Vec<_>>().join(", ");
        refuse!(
            "the owner limited subagents to this conversation's model and the profiles ({ids}); use an allowed model \
             and effort"
        );
    }
    Ok(chosen)
}

/// The route of a request, before the effort and the speed it names.
pub fn route(config: &Config, parent: &Thread, wanted: &Wanted, known: &Models) -> Result<Chosen> {
    if let Some(model) = &wanted.model {
        let (choice, alias) = pick(known, &parent.provider_id, model)?;
        let before = parent.model.as_deref().and_then(|model| called(choice, model));
        let before = parent.effort.as_ref().or(before.and_then(|alias| alias.effort.as_ref()));
        let own = before.filter(|effort| choice.current && choice.efforts.contains(effort));
        let effort = alias.and_then(|alias| alias.effort.as_ref()).or(own).or(choice.default_effort.as_ref());
        return Ok(Chosen {
            profile_id: label(choice),
            provider_id: choice.provider_id.clone(),
            account_id: choice.account_id,
            model: Some(choice.model.clone()),
            effort: effort.cloned(),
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

/// The other name of a model.
fn called<'a>(choice: &'a ModelChoice, name: &str) -> Option<&'a Alias> {
    choice.aliases.iter().find(|alias| alias.id.eq_ignore_ascii_case(name))
}

/// The model that an agent has under this very name, or else the one that it calls so too.
fn under<'a>(known: &'a Models, provider: &str, name: &str) -> Option<(&'a ModelChoice, Option<&'a Alias>)> {
    let its = || known.all().filter(|choice| choice.provider_id == provider);
    let exact = its().find(|choice| choice.model == name).map(|choice| (choice, None));
    exact.or_else(|| its().find_map(|choice| Some((choice, Some(called(choice, name)?)))))
}

/// `provider/model`, then the name of a model, then another name of one, which may say its level, then a part of one
/// that only one has. An older model has it only when no other does.
fn pick<'a>(known: &'a Models, own: &str, wanted: &str) -> Result<(&'a ModelChoice, Option<&'a Alias>)> {
    let query = wanted.trim().to_lowercase();
    if let Some(choice) = known.all().find(|choice| label(choice).to_lowercase() == query) {
        return Ok((choice, None));
    }
    let mut exact: Vec<_> = known.all().filter(|choice| choice.model.to_lowercase() == query).collect();
    let alias = |choice: &'a ModelChoice| {
        let its = query.strip_prefix(&choice.provider_id.to_lowercase()).and_then(|rest| rest.strip_prefix('/'));
        its.and_then(|name| called(choice, name)).or_else(|| called(choice, &query))
    };
    if exact.is_empty() {
        exact = known.all().filter(|choice| alias(choice).is_some()).collect();
    }
    let named = !exact.is_empty();
    let has = |text: &str| text.to_lowercase().contains(&query);
    let close = |choice: &&ModelChoice| has(&choice.name) || has(&label(choice));
    let part = |choices: &'a [ModelChoice]| choices.iter().filter(close).collect::<Vec<_>>();
    let found = [exact, part(&known.choices), part(&known.older)].into_iter().find(|found| !found.is_empty());
    let found = found.unwrap_or_default();
    let mut same = found.iter().filter(|choice| choice.provider_id == own);
    match (&found[..], same.next(), same.next()) {
        ([], ..) => refuse!("model: no installed model matches \"{wanted}\"; run boite delegate models"),
        ([one], ..) => Ok((one, alias(one).filter(|_| one.model.to_lowercase() != query))),
        (_, Some(one), None) if named => Ok((one, alias(one).filter(|_| one.model.to_lowercase() != query))),
        _ => {
            let labels = found.iter().take(8).map(|choice| label(choice)).collect::<Vec<_>>().join(", ");
            refuse!("model: \"{wanted}\" matches {} models; name one of {labels}", found.len());
        }
    }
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
            "effort: {}/{model} has no \"{wanted}\" level; expected {}",
            choice.provider_id,
            choice.efforts.join(", ")
        );
    }
    Ok(wanted.into())
}

/// A tier by its id or its name.
fn speed_of(choice: Option<&ModelChoice>, chosen: &Chosen, wanted: &str) -> Result<String> {
    let Some(model) = &chosen.model else {
        refuse!(
            "speed: this route runs on the provider's default model; name a model with --model to choose its speed"
        );
    };
    let (name, speeds) = (format!("{}/{model}", chosen.provider_id), choice.map_or(&[][..], |choice| &choice.speeds));
    if speeds.is_empty() {
        refuse!("speed: {name} offers no speed tier; leave speed out");
    }
    let is_it = |text: &str| text.eq_ignore_ascii_case(wanted);
    let Some(tier) = speeds.iter().find(|tier| is_it(&tier.id) || is_it(&tier.label)) else {
        let known = speeds.iter().map(|tier| &*tier.id).collect::<Vec<_>>().join(", ");
        refuse!("speed: {name} has no \"{wanted}\" tier; expected {known}");
    };
    Ok(tier.id.clone())
}

fn is_allowed(config: &Config, parent: &Thread, chosen: &Chosen, known: &Models) -> bool {
    let own = (&parent.provider_id, parent.model.as_ref(), &parent.effort);
    let saved = config.profiles.iter().map(|profile| (&profile.provider_id, Some(&profile.model), &profile.effort));
    [own].into_iter().chain(saved).any(|(provider, model, effort)| {
        // One saved under an older name says a level by it.
        let found = model.and_then(|model| under(known, provider, model));
        let level = found.and_then(|(_, alias)| alias?.effort.as_ref());
        let model = found.map(|(choice, _)| &choice.model).or(model);
        *provider == chosen.provider_id
            && model == chosen.model.as_ref()
            && effort.as_ref().or(level) == chosen.effort.as_ref()
    })
}

/// Refuses a model or an effort that an agent is known not to have.
pub fn check(db: &Db, provider: &Provider, profile: &Profile) -> Result<()> {
    let Some(listed) = models::offered(db, provider, profile.account_id)? else { return Ok(()) };
    let Some((model, _)) = resolve(&listed, &profile.model) else {
        refuse!("{} has no model {}.", provider.name, profile.model);
    };
    let mut levels = model.effort.iter().flat_map(|effort| &effort.levels);
    if let Some(effort) = &profile.effort
        && !levels.any(|level| level.id == *effort)
    {
        refuse!("{} has no reasoning level {effort}.", model.name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::pick;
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
            current: false,
        };
        let named = |id: &str| Alias { id: id.into(), effort: Some("low".into()) };
        let gpt = ModelChoice { aliases: vec![named("gpt-low")], ..choice("codex", "gpt-6", "GPT 6") };
        let choices = vec![
            choice("claude", "opus", "Opus 5"),
            choice("claude", "sonnet", "Sonnet 5"),
            gpt,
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
            let found = pick(&known, "claude", wanted).map_err(|error| error.problem().message);
            let found = found.map(|(choice, alias)| match alias.and_then(|alias| alias.effort.as_ref()) {
                Some(effort) => format!("{} {effort}", super::label(choice)),
                None => super::label(choice),
            });
            match (found, expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found, expected),
                (Err(why), Err(expected)) => assert!(why.contains(expected), "{wanted}: {why}"),
                (found, _) => panic!("{wanted}: {found:?}"),
            }
        }
    }
}
