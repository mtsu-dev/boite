//! `boite plugin`: the card on which an agent asks for one, and the folder that its author works in. And `boite <name>
//! ...` for a name that a plugin brings.

use crate::boite::{Boite, Said, word};
use crate::settings::{self, NEXT};
use anyhow::{Context, Result, anyhow, bail};
use api::plugins::{AppKind, BUILT_IN, Dev, DevParams, InspectParams, Plugin, Run, RunParams, Uninstall};
use api::settings::{Request, RequestParams, SettingAsk};
use api::{ById, ThreadId};
use client::Client;
use std::env;

/// Whether `boite <word> ...` can only be a command of a plugin.
pub fn is_name(word: &str) -> bool {
    !word.is_empty() && !word.starts_with('-') && !BUILT_IN.contains(&word)
}

/// Runs it with its words as they were typed, and answers as it did.
pub async fn run(client: Client, agent: Option<ThreadId>, name: String, args: Vec<String>) -> Result<Said> {
    let cwd = env::current_dir()?.to_string_lossy().into_owned();
    let asked = RunParams { thread_id: agent, name: name.clone(), args, cwd };
    let mut ran = client.call::<Run>(&asked).await.map_err(|problem| match &*name {
        "council" => anyhow!("unknown command council: it is boite delegate council <request>"),
        _ => anyhow!(problem.message),
    })?;
    if ran.truncated {
        ran.stderr += &format!("boite: {name}'s output was cut at 1 MB per stream\n");
    }
    let value = serde_json::to_value(&ran)?;
    Ok(Said { output: ran.stdout, errors: ran.stderr, code: ran.exit_code, value })
}

/// Nothing is read before the person asks for its preview, and only they install.
pub async fn add(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let url = boite.word(0, "the repository: a URL, its page or owner/repo")?.to_string();
    let reason = settings::reason(&boite)?;
    let Some(thread_id) = boite.agent else {
        bail!("plugin add puts a card in an agent's thread: from a terminal, paste the URL in Settings > Plugins");
    };
    let plugin = Some(InspectParams { url, at: boite.args.text("--ref").map(Into::into) });
    let page = Some("plugins".into());
    let asked = RequestParams { thread_id, reason, key: None, value: None, page, section: None, plugin, machine: None };
    let answer = boite.call::<Request>(asked).await?;
    let SettingAsk::Open { plugin: Some(plugin), .. } = &answer.setting else { bail!("the card is about no plugin") };
    let source = plugin.at.as_ref().map_or_else(|| plugin.url.clone(), |at| format!("{} at {at}", plugin.url));
    let card = format!("card: Preview opens Settings > Plugins with {source} read; the user installs it there or not");
    Said::new([format!("requested: {}", answer.question_id), card, NEXT.into()], &answer)
}

pub async fn dev(boite: Boite) -> Result<Said> {
    if let Some(id) = boite.args.text("--remove").map(str::to_string) {
        boite.no_more_than(0)?;
        let plugin = boite.call::<Uninstall>(ById { id: id.clone() }).await?;
        return Said::new([format!("removed {id}; its folder and data stay")], &plugin);
    }
    boite.no_more_than(1)?;
    let folder = boite.word(0, "one folder that holds boite-plugin.json, or --remove <id>")?;
    let path = env::current_dir()?.join(folder).to_str().context("the folder has no name in UTF-8")?.to_string();
    let plugin = boite.call::<Dev>(DevParams { path: path.clone() }).await?;
    Said::new(brought(&plugin, &path), &plugin)
}

/// What an author wants to see after an edit: all that Boite took from the folder.
fn brought(plugin: &Plugin, folder: &str) -> Vec<String> {
    let version = plugin.version.as_ref().map(|version| format!(" {version}")).unwrap_or_default();
    let from = plugin.dev_path.as_deref().unwrap_or(folder);
    let mut lines = vec![format!("{}{version} runs from {from}", plugin.id)];
    let mut tell = |what: &str, all: Vec<String>| {
        if !all.is_empty() {
            lines.push(format!("{what}: {}", all.join(", ")));
        }
    };
    if let Some(adds) = &plugin.adds {
        tell("commands", adds.commands.iter().map(|name| format!("boite {name}")).collect());
        tell("skills", adds.skills.clone());
        tell("slash commands", adds.slash_commands.iter().map(|name| format!("/{name}")).collect());
        tell("prompt", adds.prompt.then(|| "added to every new agent session's guide".into()).into_iter().collect());
    }
    tell("permissions", plugin.permissions.iter().flatten().map(word).collect());
    if let Some(app) = &plugin.app {
        let kind = if app.kind == AppKind::Service { "service" } else { "desktop app" };
        let error = app.error.as_ref().map(|error| format!(" ({error})")).unwrap_or_default();
        tell(kind, vec![word(&app.status) + &error]);
    }
    tell("error", plugin.error.clone().into_iter().collect());
    lines
}
