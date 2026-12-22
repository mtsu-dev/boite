//! `boite browser run`: many steps in one call, with the loops and the conditions that a chain of commands cannot
//! hold. The script runs in a page of its own, which has no rights and no address. What it asks is performed here,
//! with those of the agent.

use super::{
    Asked, Boite, Said, leaves_a_page, told,
    words::{self, Words},
};
use anyhow::{Context, Result, bail};
use api::browser::{Action, Look, Script, Shown};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io, path::Path};

const SCOPE: &str = include_str!("run.js");

/// What a script asks: a step to perform, or a line to print.
#[derive(Deserialize)]
#[serde(untagged)]
enum Ask {
    Step { id: u32, label: String, words: Vec<String> },
    Say { to: String, text: String },
}

#[derive(Deserialize)]
struct Over {
    steps: u32,
    result: Option<Value>,
    #[serde(rename = "where")]
    place: Option<String>,
    error: Option<String>,
}

pub async fn run(boite: Boite) -> Result<Said> {
    let mut words = Words::new("run", &boite.args.words[1..]);
    let mut tab = words.tab()?;
    let file = words.need("a script file, or - to read it from what is piped in")?;
    // Its options may come on either side of the script.
    tab = tab.or(words.tab()?);
    let (source, name) = match file.as_str() {
        "-" => (io::read_to_string(io::stdin())?, "script.js".into()),
        file => {
            let name = Path::new(file).file_name().context("this names no file")?.to_string_lossy();
            (fs::read_to_string(file).with_context(|| format!("could not read {file}"))?, name.into_owned())
        }
    };
    let start = format!("{SCOPE}\nstart({}, {}, {})", json!(source), json!(name), json!(words.left()));
    let mut next = Script { start: Some(start), answers: vec![] };
    let over = loop {
        let told = boite.act(None, Action::Script(next)).await?.value.unwrap_or_default();
        if told["over"] == true {
            break serde_json::from_value::<Over>(told)?;
        }
        let mut answers = vec![];
        for ask in serde_json::from_value::<Vec<Ask>>(told["asks"].clone())? {
            match ask {
                Ask::Say { to, text } if to == "err" => eprintln!("{text}"),
                Ask::Say { text, .. } => println!("{text}"),
                Ask::Step { id, label, words } => answers.push(match boite.perform(&label, &words, &mut tab).await {
                    Ok(reply) => json!({ "id": id, "reply": reply }),
                    Err(error) => json!({ "id": id, "error": format!("{error:#}") }),
                }),
            }
        }
        next = Script { start: None, answers };
    };
    boite.ended(over, tab).await
}

impl Boite {
    /// One step of a script, in the tab it works in.
    async fn perform(&self, label: &str, typed: &[String], tab: &mut Option<String>) -> Result<Value> {
        let asked = words::read(typed)?;
        let asked = Asked { tab: asked.tab.or_else(|| tab.clone()), ..asked };
        let (reply, lines) = self.step(&asked).await?;
        // A new tab becomes the one of the script, and so does the one it names. One that a page opens does not.
        if matches!(asked.action, Action::Open { .. } | Action::Activate) {
            *tab = reply["tabId"].as_str().map(Into::into);
        }
        if leaves_a_page(&asked.action) && lines != ["✓ Done"] {
            println!("> {label}\n{}", lines.join("\n"));
        }
        Ok(reply)
    }

    async fn ended(&self, over: Over, tab: Option<String>) -> Result<Said> {
        let Over { steps, result, place, error } = over;
        if let Some(error) = error {
            let place = place.unwrap_or_default();
            println!("✗ {place}: {error}");
            let look = Look { interactive: true, view: Some(Shown::Full), ..Look::default() };
            // So that the next call starts from there.
            if let Ok(page) = self.act(tab, Action::Snapshot(look)).await {
                let [title, url] = [&page.title, &page.url].map(|said| said.as_deref().unwrap_or_default());
                println!("page now: {title}  {url}\n{}", told::text(&page.value.unwrap_or_default()["text"]));
            }
            bail!("browser run stopped at {place}");
        }
        let value = json!({ "steps": steps, "result": result });
        if let Some(result) = &result {
            return Said::new([told::text(result)], &value);
        }
        let page = self.act(tab, Action::Activate).await.ok();
        let page = page
            .map(|page| format!("; the page is {}  {}", page.title.unwrap_or_default(), page.url.unwrap_or_default()));
        let steps = format!("✓ {steps} {}{}", if steps == 1 { "step" } else { "steps" }, page.unwrap_or_default());
        Said::new([steps], &value)
    }
}
