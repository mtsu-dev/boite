//! `boite browser`: what an agent does in the browser of its conversation, and what it reads there.

mod files;
mod run;
mod told;
mod words;

pub use words::sort;

use crate::commands::{Boite, Said};
use anyhow::{Context, Result};
use api::browser::{Action, Command, CommandParams, Look, Reply, Shown};
use serde_json::{Value, json};
use words::Asked;

pub const HELP: &str = include_str!("browser/help.txt");
/// Of the page an action leaves. One an agent wants whole is one snapshot away.
const LEFT: usize = 8000;

pub async fn browser(boite: Boite) -> Result<Said> {
    if boite.args.words.first().is_some_and(|word| word == "run") {
        return run::run(boite).await;
    }
    let asked = words::read(&boite.args.words)?;
    let (mut value, mut lines) = boite.step(&asked).await?;
    if !asked.quiet && leaves_a_page(&asked.action) {
        // Of the current tab: a click can have opened another.
        let look = Look { interactive: true, view: Some(Shown::Diff), max_chars: Some(LEFT), ..Look::default() };
        // The action is done, whatever becomes of its page.
        if let Ok(page) = boite.act(None, Action::Snapshot(look)).await {
            if page.tab_id.as_deref() != value["tabId"].as_str() {
                lines.push(format!("  a new window is the current tab: {}", page.tab_id.clone().unwrap_or_default()));
                value["pageTab"] = json!(page.tab_id);
            }
            lines.extend(told::left(&page));
            value["page"] = page.value.map(|page| page["text"].clone()).unwrap_or_default();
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
    async fn act(&self, tab_id: Option<String>, action: Action) -> Result<Reply> {
        self.call::<Command>(CommandParams { thread_id: self.thread()?, tab_id, action }).await
    }

    /// One command, with the file it writes, and the lines that tell of it.
    async fn step(&self, asked: &Asked) -> Result<(Value, Vec<String>)> {
        let Asked { action, tab, output, .. } = asked;
        if let Action::DownloadRead { download_id, .. } = action {
            return self.save(download_id, output.as_deref()).await;
        }
        let mut reply = self.act(tab.clone(), action.clone()).await?;
        if let Some(screenshot) = reply.screenshot.take() {
            let path = files::write(output.as_deref().unwrap_or("screenshot.png"), &screenshot.base64)?;
            let path = path.to_str().context("this folder has a name that is no text")?.to_string();
            return Ok((json!({ "path": path, "tabId": reply.tab_id }), vec![path]));
        }
        let lines = told::lines(action, &reply)?;
        Ok((json!(reply), lines))
    }
}
