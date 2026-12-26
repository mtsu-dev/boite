//! `boite browser`: what an agent does in the browser of its conversation, and what it reads there.

mod files;
mod parse;
mod passkey;
mod recipe;
mod run;
mod told;
mod words;

pub use words::is_text;

use crate::{
    boite::{Boite, Said},
    reach::boiteos,
};
use anyhow::{Result, bail};
use api::browser::{Action, Command, CommandParams, Look, Reply, Shown};
use parse::Asked;
use serde_json::{Value, json};

pub const HELP: &str = include_str!("browser/help.txt");
/// Of the page an action leaves. One an agent wants whole is one snapshot away.
const LEFT: usize = 8000;

pub async fn browser(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.clone();
    match typed.first().map(String::as_str) {
        Some("run") => return run::run(&boite, &typed[1..]).await,
        Some("recipe") => return recipe::recipe(&boite, &typed[1..]).await,
        Some("passkey") => return passkey::passkey(&boite, &typed[1..]).await,
        _ => {}
    }
    let asked = parse::read(&typed)?;
    let (mut value, mut lines) = boite.step(&asked).await?;
    if let Action::Open { url, .. } | Action::Navigate { url } = &asked.action {
        // After what the site answered: a short address or a sign-in leads to another one.
        let reached = value["url"].as_str().filter(|reached| !reached.is_empty()).unwrap_or(url);
        lines.extend(boite.recipes_of(reached).await);
    }
    if leaves_a_page(&asked.action) {
        // Even with -q: a request shows no dialog, so nobody else tells of it.
        lines.extend(boite.passkeys_wait().await);
        if !asked.quiet {
            boite.look(asked.tab.as_deref(), &mut value, &mut lines).await;
        }
    }
    Said::new(lines, &value)
}

/// Whether an agent wants to see what became of the page.
fn leaves_a_page(action: &Action) -> bool {
    matches!(
        action,
        Action::Open { .. }
            | Action::Navigate { .. }
            | Action::History { .. }
            | Action::Click(_)
            | Action::Hover { .. }
            | Action::Check { .. }
            | Action::Uncheck { .. }
            | Action::Fill { .. }
            | Action::Type { .. }
            | Action::Select { .. }
            | Action::Press { .. }
            | Action::Scroll { .. }
            | Action::Wait(_)
    )
}

impl Boite {
    async fn act(&self, tab: Option<String>, action: Action) -> Result<Reply> {
        self.act_for(None, tab, action).await
    }

    async fn act_for(&self, script: Option<String>, tab_id: Option<String>, action: Action) -> Result<Reply> {
        // The core would say the same, a call later.
        if let Some(problem) = boite_core::browser_refusal(&action) {
            bail!(problem);
        }
        let boiteos = boiteos();
        self.call::<Command>(CommandParams { thread_id: self.thread()?, tab_id, script, action, boiteos }).await
    }

    /// One command, with the file it writes, and the lines that tell of it.
    async fn step(&self, asked: &Asked) -> Result<(Value, Vec<String>)> {
        let Asked { action, tab, script, output, .. } = asked;
        if let Action::DownloadRead { download_id, .. } = action {
            return self.save(download_id, output.as_deref()).await;
        }
        let mut reply = self.act_for(script.clone(), tab.clone(), action.clone()).await?;
        if let Some(screenshot) = reply.screenshot.take() {
            return files::picture(&screenshot, output.as_deref(), reply.tab_id);
        }
        if let Some(recording) = reply.recording.take() {
            return self.film(recording, reply.tab_id).await;
        }
        let lines = told::lines(action, &reply)?;
        Ok((api::to_value(&reply)?, lines))
    }

    /// The page an action leaves, of the current tab: a click can have opened another.
    async fn look(&self, tab: Option<&str>, value: &mut Value, lines: &mut Vec<String>) {
        let look = Look { interactive: true, view: Some(Shown::Diff), max_chars: Some(LEFT), ..Look::default() };
        // The action is done, whatever becomes of its page.
        let Ok(page) = self.act(None, Action::Snapshot(look)).await else { return };
        let was = value["tabId"].as_str().or(tab);
        if let (Some(was), Some(is)) = (was, page.tab_id.as_deref())
            && was != is
        {
            lines.push(format!("  a new window is the current tab: {is}"));
            value["pageTab"] = json!(is);
        }
        let page = page.value.unwrap_or_default();
        let is_same = page["unchanged"] == true;
        value["page"] = if is_same { json!("") } else { page["text"].clone() };
        match page["diff"] == true {
            _ if is_same => lines.push("  the page did not change".into()),
            true => lines.push(told::text(&page["text"])),
            false => lines.extend(["page (snapshot -i):".into(), told::text(&page["text"])]),
        }
    }
}
