//! `boite browser recipe`: scripts of `boite browser run` kept on this machine under a name. One is kept only once it
//! ran to its end, and one that stops says how to repair it, so an agent never needs another one for that.

use super::{
    Boite, Said,
    run::{self, Ran, Stopped, host},
    words::Words,
};
use crate::talk::told::ago;
use anyhow::{Context, Result, anyhow, bail};
use api::{
    Time,
    browser::{Action, Recipe},
};
use serde_json::json;
use std::collections::BTreeSet;

/// The most that a core keeps with one.
const SITES: usize = 20;
/// Named when their site is opened. The others are in the list.
const NAMED: usize = 5;

/// What it does, how to run it and whether it still works.
fn told(recipe: &Recipe) -> Vec<String> {
    let Recipe { name, about, runs, .. } = recipe;
    let state = match &recipe.last_run {
        None => "never run".into(),
        Some(last) if last.ok => {
            format!("{runs} {}, last passed {}", if *runs == 1 { "run" } else { "runs" }, ago(Time(last.at)))
        }
        Some(last) => {
            let why = last.error.as_deref().unwrap_or("a step failed");
            format!("broken since {}: {why}; repair it before relying on it", ago(Time(last.at)))
        }
    };
    let usage = recipe.usage.as_ref().map(|usage| format!(" {usage}")).unwrap_or_default();
    let sites = if recipe.sites.is_empty() { "any site".into() } else { recipe.sites.join(", ") };
    vec![format!("{name}  {about}"), format!("  boite browser recipe run {name}{usage}"), format!("  {sites}; {state}")]
}

pub async fn recipe(boite: &Boite, typed: &[String]) -> Result<Said> {
    let (command, rest) = typed.split_first().map_or(("list", typed), |(command, rest)| (command.as_str(), rest));
    let mut words = Words::new(&format!("recipe {command}"), rest);
    let which = "a recipe name; browser recipe list shows them";
    match command {
        "list" => {
            words.none()?;
            let recipes = boite.recipes().await?;
            let mut lines: Vec<_> = recipes.iter().flat_map(told).collect();
            if lines.is_empty() {
                lines.push(
                    "no recipe on this machine yet; once a task works as a script, keep it with browser recipe save"
                        .into(),
                );
            }
            Said::new(lines, &json!({ "recipes": recipes }))
        }
        "show" => {
            let recipe = boite.recipe(&words.need(which)?).await?;
            words.none()?;
            let source = recipe.source.clone().unwrap_or_default();
            Said::new(told(&recipe).into_iter().chain([String::new(), source]), &recipe)
        }
        "delete" => {
            let name = words.need(which)?;
            words.none()?;
            boite.act(None, Action::RecipeDelete { name: name.clone() }).await?;
            Said::new([format!("✓ Deleted recipe {name}")], &json!({ "name": name, "deleted": true }))
        }
        "save" => save(boite, words).await,
        "run" => {
            let (name, tab) = words.script(which)?;
            run(boite, &name, &words.rest, tab).await
        }
        _ => bail!(
            "browser recipe {command} is not a command; use list, run, save, show or delete; boite browser help describes them"
        ),
    }
}

/// Runs the script first, with these words: only one that works is kept, for the sites its run went to.
async fn save(boite: &Boite, mut words: Words) -> Result<Said> {
    let (mut about, mut usage, mut tab, mut named) = (None, None, None, vec![]);
    // From the first word of the script on, all of them are its own.
    while let Some(word) = words.rest.first().cloned() {
        let given = match word.as_str() {
            "--about" => &mut about,
            "--usage" => &mut usage,
            "--tab" => &mut tab,
            _ if named.len() == 2 => break,
            _ => {
                named.extend(words.next());
                continue;
            }
        };
        words.next();
        if given.is_some() {
            bail!("browser recipe save accepts one {word}");
        }
        *given = Some(words.next().with_context(|| format!("browser recipe save {word} needs a value"))?);
    }
    let mut named = named.into_iter();
    let name = named.next().context("browser recipe save needs a name, then the script file or - for stdin")?;
    let draft = |about: &str, usage: &Option<String>, source: &str, sites: Vec<String>| Action::RecipeSave {
        name: name.clone(),
        about: about.into(),
        usage: usage.clone().filter(|usage| !usage.is_empty()),
        source: source.into(),
        sites,
    };
    let refused = |action: &Action| boite_core::browser_refusal(action).map_or(Ok(()), |problem| Err(anyhow!(problem)));
    refused(&Action::RecipeGet { name: name.clone() })?;
    let file = named.next().filter(|file| !file.is_empty());
    let file =
        file.with_context(|| format!("browser recipe save {name} needs the script file, or - to read it from stdin"))?;
    if about.is_none() || usage.is_none() {
        // A script that was repaired keeps what was said of it.
        let before = boite.recipe(&name).await.ok();
        about = about.or(before.as_ref().map(|before| before.about.clone()));
        usage = usage.or(before.and_then(|before| before.usage));
    }
    let about = about.with_context(|| {
        format!("browser recipe save {name} needs --about \"<what it does>\": no recipe of that name to keep it from")
    })?;
    let (source, _) = run::source(&file)?;
    refused(&draft(&about, &usage, &source, vec![]))?;
    let ran = boite.script(&source, &format!("{name}.js"), &words.rest, tab.clone()).await;
    let Ran { mut lines, value, mut sites } = ran.map_err(|error| match error.downcast::<Stopped>() {
        Ok(Stopped { place, .. }) => {
            anyhow!("recipe {name} not saved: its run stopped at {place}; fix the script and save it again")
        }
        Err(other) => other,
    })?;
    // One that only asked an address for something did it from a site too.
    let end = boite.tab_of(tab.as_deref()).await;
    sites.extend(end.and_then(|tab| host(tab["url"].as_str()?)));
    let sites = sites.into_iter().take(SITES).collect();
    let kept = boite.act(None, draft(&about, &usage, &source, sites)).await?;
    let kept: Recipe = serde_json::from_value(kept.value.unwrap_or_default())?;
    lines.push(format!("✓ Kept recipe {name}"));
    lines.extend(told(&kept).into_iter().skip(1));
    Said::new(lines, &json!({ "recipe": kept, "run": value }))
}

async fn run(boite: &Boite, name: &str, args: &[String], tab: Option<String>) -> Result<Said> {
    let recipe = boite.recipe(name).await?;
    let source = recipe.source.unwrap_or_default();
    let ran = boite.script(&source, &format!("{name}.js"), args, tab).await;
    let error = ran.as_ref().err().map(|error| match error.downcast_ref::<Stopped>() {
        Some(Stopped { place, why }) => (place.clone(), format!("{place}: {why}")),
        None => (format!("{error:#}"), format!("{error:#}")),
    });
    let told = error.as_ref().map(|(_, why)| why.chars().take(2000).collect());
    let ended = Action::RecipeResult { name: name.into(), ok: error.is_none(), error: told };
    // The run says how it ended, kept or not.
    let _ = boite.act(None, ended).await;
    if let Some((place, _)) = error {
        println!("recipe {name} needs a repair: the site changed or the script missed a case.");
        println!("boite browser recipe show {name} prints its script; fix it against the page above, then");
        let usage = recipe.usage.as_deref().unwrap_or("[args...]");
        println!("boite browser recipe save {name} <file|-> {usage} runs it and keeps it under the same name.");
        bail!("recipe {name} stopped at {place}");
    }
    let Ran { lines, value, .. } = ran?;
    Said::new(lines, &value)
}

impl Boite {
    async fn recipes(&self) -> Result<Vec<Recipe>> {
        let listed = self.act(None, Action::Recipes).await?.value.unwrap_or_default();
        Ok(serde_json::from_value(listed["recipes"].clone())?)
    }

    async fn recipe(&self, name: &str) -> Result<Recipe> {
        let found = self.act(None, Action::RecipeGet { name: name.into() }).await?;
        Ok(serde_json::from_value(found.value.unwrap_or_default())?)
    }

    /// The recipes kept for a site that an agent opens: it runs one rather than drive its pages again.
    pub(super) async fn recipes_of(&self, url: &str) -> Option<String> {
        let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_string();
        let host = bare(&host(url)?);
        let is_below =
            |one: &str, other: &str| one.strip_suffix(other).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        let is_of = |recipe: &Recipe| {
            let sites: BTreeSet<_> = recipe.sites.iter().map(|site| bare(site)).collect();
            sites.iter().any(|site| is_below(&host, site) || is_below(site, &host))
        };
        let found: Vec<_> = self.recipes().await.ok()?.into_iter().filter(is_of).collect();
        let named: Vec<_> =
            found.iter().take(NAMED).map(|recipe| format!("{} ({})", recipe.name, recipe.about)).collect();
        let more = found.len().checked_sub(NAMED).filter(|more| *more > 0);
        let more = more.map(|more| format!(", and {more} more in browser recipe list")).unwrap_or_default();
        (!named.is_empty()).then(|| {
            format!("  recipes kept for this site: {}{more}; browser recipe run <name> runs one", named.join(", "))
        })
    }
}
