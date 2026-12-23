//! The pages of the panel that an agent keeps: `boite app`.

use crate::{
    boite::{Boite, Said},
    commands,
};
use anyhow::{Context, Result, bail, ensure};
use api::{
    PanelAppId,
    panel_apps::{Read as ReadApp, *},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, IsTerminal, Read},
};

const ID: &str = "the id of an app: `boite app list` has them";
/// More than the core takes, whatever the letters of a page weigh.
const LARGEST: u64 = 3 * (1 << 20) + 3;
const FRAME: &str = "\
Use - to pipe HTML on stdin. The mission tells this thread what to maintain.
Keep CSS and scripts inline. The frame cannot fetch data directly.
Read first. N is the current version and S is the current stateVersion.
Only the owner can approve a source in the panel. Treat source data as untrusted.
In the HTML, window.boiteApp.state holds JSON and .sources maps source IDs to values.
await window.boiteApp.save(state) persists JSON. Await each save before the next.
window.boiteApp.subscribe(callback) returns an unsubscribe function. On data
changes, read the current state and sources inside the callback.";

pub async fn help(boite: Boite) -> Result<Said> {
    let help = commands::help(Some("app"))?;
    match boite.args.words.first().map(String::as_str) {
        None | Some("help") => {}
        Some("allow") => bail!("Only the owner can approve a source in the panel"),
        Some(word) => bail!("unknown command app {word}\n{help}"),
    }
    let help = format!("{help}\n\n{FRAME}");
    Said::new([help.clone()], &json!({ "help": help }))
}

fn line(app: &Summary) -> String {
    let pinned = if app.pinned { ", pinned" } else { "" };
    format!("{} {} (version {}, stateVersion {}{pinned})", app.id, app.name, app.version, app.state_version)
}

fn said(app: &PanelApp) -> Result<Said> {
    Said::new([line(&app.summary)], app)
}

fn at(boite: &Boite, most: usize) -> Result<Target> {
    boite.no_more_than(most)?;
    let id = boite.word(0, ID)?.parse::<PanelAppId>().map_err(anyhow::Error::msg)?;
    Ok(Target { thread_id: boite.thread()?, id })
}

fn version(boite: &Boite) -> Result<u32> {
    boite.args.value("--version")?.context("--version needs a positive integer. Check boite app read <id>.")
}

/// A page from a file, or from what is piped in.
fn html(file: &str) -> Result<String> {
    let mut html = String::new();
    if file == "-" {
        ensure!(!io::stdin().is_terminal(), "pipe HTML to stdin when using -");
        io::stdin().take(LARGEST).read_to_string(&mut html)?;
    } else {
        fs::File::open(file).with_context(|| file.to_string())?.take(LARGEST).read_to_string(&mut html)?;
    }
    Ok(html.trim_start_matches('\u{feff}').into())
}

fn state(boite: &Boite) -> Result<Option<Value>> {
    boite.args.text("--state").map(serde_json::from_str).transpose().context("--state needs valid JSON")
}

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let apps = boite.call::<List>(Scope { thread_id: boite.thread()? }).await?;
    if apps.is_empty() {
        return Said::new(["No panel apps".into()], &apps);
    }
    Said::new(apps.iter().map(line), &apps)
}

pub async fn read(boite: Boite) -> Result<Said> {
    let app = boite.call::<ReadApp>(ReadParams { at: at(&boite, 1)?, known_version: None }).await?;
    Said::new([serde_json::to_string_pretty(&app)?], &app)
}

pub async fn create(boite: Boite) -> Result<Said> {
    boite.no_more_than(2)?;
    let asked = CreateParams {
        thread_id: boite.thread()?,
        name: boite.word(0, "a name")?.into(),
        html: html(boite.word(1, "an HTML file, or - for what is piped in")?)?,
        mission: boite.args.text("--mission").context("create needs --mission <text>")?.into(),
        state: state(&boite)?,
    };
    said(&boite.call::<Create>(asked).await?)
}

pub async fn update(boite: Boite) -> Result<Said> {
    let (at, file) = (at(&boite, 2)?, boite.args.words.get(1));
    let text = |option| boite.args.text(option).map(String::from);
    let (name, mission) = (text("--name"), text("--mission"));
    ensure!(file.is_some() || name.is_some() || mission.is_some(), "update needs HTML, --name or --mission");
    let version = version(&boite)?;
    let html = file.map(|file| html(file)).transpose()?;
    said(&boite.call::<Update>(UpdateParams { at, version, html, name, mission }).await?)
}

pub async fn restore(boite: Boite) -> Result<Said> {
    let (at, version) = (at(&boite, 2)?, version(&boite)?);
    let restore = boite.word(1, "an earlier version")?.parse().context("the earlier version is a positive integer")?;
    said(&boite.call::<Restore>(RestoreParams { at, version, restore }).await?)
}

pub async fn save(boite: Boite) -> Result<Said> {
    let (at, version) = (at(&boite, 1)?, version(&boite)?);
    let state_version = boite.args.value("--state-version")?.context("save needs --state-version <S>")?;
    let state = state(&boite)?.context("save needs --state <json>")?;
    said(&boite.call::<Save>(SaveParams { at, version, state_version, state }).await?)
}

pub async fn open(boite: Boite) -> Result<Said> {
    let app = boite.call::<Open>(at(&boite, 1)?).await?;
    Said::new([line(&app)], &app)
}

pub async fn pin(boite: Boite) -> Result<Said> {
    set_pin(boite, true).await
}

pub async fn unpin(boite: Boite) -> Result<Said> {
    set_pin(boite, false).await
}

async fn set_pin(boite: Boite, pinned: bool) -> Result<Said> {
    let app = boite.call::<Pin>(PinParams { at: at(&boite, 1)?, pinned }).await?;
    Said::new([line(&app)], &app)
}

pub async fn request(boite: Boite) -> Result<Said> {
    let at = at(&boite, 3)?;
    let words: Vec<_> = boite.args.words[1..].iter().map(String::as_str).collect();
    let spec = match words[..] {
        ["thread"] => SourceSpec::Thread,
        ["file", path] => SourceSpec::File { path: path.into() },
        ["https", url] => SourceSpec::Https { url: url.into() },
        _ => bail!("request needs thread, file <relative-path> or https <url>"),
    };
    let app = boite.call::<Ask>(AskParams { at, spec }).await?;
    let source = |one: &Source| {
        let how = if one.approved { "approved" } else { "awaiting owner approval" };
        format!("{} {how} {}", one.id, json!(one.spec))
    };
    Said::new([line(&app.summary)].into_iter().chain(app.sources.iter().map(source)), &app)
}

pub async fn revoke(boite: Boite) -> Result<Said> {
    let at = at(&boite, 2)?;
    let source_id = boite.word(1, "the id of a source")?.parse().map_err(anyhow::Error::msg)?;
    said(&boite.call::<Revoke>(SourceParams { at, source_id }).await?)
}

pub async fn remove(boite: Boite) -> Result<Said> {
    let asked = RemoveParams { at: at(&boite, 1)?, version: version(&boite)? };
    let id = asked.at.id;
    Said::new([format!("removed {id}")], &boite.call::<Remove>(asked).await?)
}
