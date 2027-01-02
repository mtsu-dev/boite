//! `boite browser run`: many steps in one call, with the loops and the conditions that a chain of commands cannot
//! hold. The script runs in a page of its own, which has no rights and no address. What it asks is performed here,
//! with those of the agent.

use super::{
    Asked, Boite, Said, leaves_a_page, parse,
    told::{self, titled},
    words::Words,
};
use anyhow::{Context, Error, Result, bail};
use api::{
    browser::{Action, Look, Script, Shown},
    rules::here,
};
use boite_core::typed;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt, fs, io, path::Path};

const SCOPE: &str = include_str!("run.js");

/// A script that stopped, and where.
#[derive(Debug)]
pub struct Stopped {
    pub place: String,
    pub why: String,
}

impl std::error::Error for Stopped {}

impl fmt::Display for Stopped {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "browser run stopped at {}", self.place)
    }
}

/// What a script asks: a step to perform, a line to print, or to be told apart from other sites.
#[derive(Deserialize)]
#[serde(untagged)]
enum Ask {
    Step {
        id: u32,
        label: String,
        /// In the words of `boite browser`, or as its action.
        #[serde(default)]
        words: Vec<String>,
        #[serde(default)]
        action: Value,
        #[serde(default)]
        output: Option<String>,
        #[serde(default)]
        tab: Option<String>,
    },
    Say {
        to: String,
        text: String,
    },
}

#[derive(Deserialize)]
struct Over {
    steps: u32,
    /// None when it returned nothing, which `null` is not.
    #[serde(default, deserialize_with = "here")]
    result: Option<Value>,
    /// The one of its last step.
    tab: Option<String>,
    #[serde(rename = "where")]
    place: Option<String>,
    error: Option<String>,
    /// The script is no script.
    parse: Option<String>,
}

/// What a script that ran to its end leaves.
pub struct Ran {
    pub lines: Vec<String>,
    pub value: Value,
    /// The hosts it went to.
    pub sites: BTreeSet<String>,
}

/// A script file, or what is piped in, with the name its errors tell.
pub fn source(file: &str) -> Result<(String, String)> {
    if file == "-" {
        return Ok((io::read_to_string(io::stdin())?, "stdin.js".into()));
    }
    let name = Path::new(file).file_name().context("this names no file")?.to_string_lossy();
    Ok((fs::read_to_string(file).with_context(|| format!("could not read {file}"))?, name.into_owned()))
}

pub async fn run(boite: &Boite, typed: &[String]) -> Result<Said> {
    let mut words = Words::new("run", typed);
    let what = "a script file, or - to read it from stdin; boite browser help shows what a script can call";
    let (file, tab) = words.script(what)?;
    let (source, name) = source(&file)?;
    let Ran { lines, value, .. } = boite.script(&source, &name, &words.rest, tab).await?;
    Said::new(lines, &value)
}

/// The host of an address.
pub fn host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let place = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let end = place.rfind(':').filter(|at| place[*at..].bytes().skip(1).all(|byte| byte.is_ascii_digit()));
    let host = place[..end.unwrap_or(place.len())].to_lowercase();
    (["http", "https"].contains(&scheme) && !host.is_empty()).then_some(host)
}

impl Boite {
    /// Runs a script to its end. Each of its steps is printed when it is done.
    pub(super) async fn script(
        &self,
        source: &str,
        name: &str,
        args: &[String],
        mut tab: Option<String>,
    ) -> Result<Ran> {
        let start = format!("{SCOPE}\nstart({}, {}, {})", json!(source), json!(name), json!(args));
        let is_aimed = tab.is_some();
        // Its first step may ask for a new tab, and nobody would hear that this one is not there.
        if let Some(wanted) = &tab
            && self.tab_of(Some(wanted)).await.is_none()
        {
            bail!("no browser tab {wanted} in this conversation; browser status lists them");
        }
        let (mut next, mut sites) = (Script { start: Some(start), ..Script::default() }, BTreeSet::new());
        let over = loop {
            let told = self.act(None, Action::Script(next)).await?.value.unwrap_or_default();
            if told["over"] == true {
                break api::from_value::<Over>(&told)?;
            }
            let script = told["id"].as_str().map(String::from);
            let mut answers = vec![];
            for ask in api::from_value::<Vec<Ask>>(&told["asks"])? {
                match ask {
                    Ask::Say { to, text } if to == "site" => sites.extend(host(&text)),
                    Ask::Say { to, text } if to == "err" => eprintln!("{text}"),
                    Ask::Say { text, .. } => println!("{text}"),
                    Ask::Step { id, label, words, action, output, tab: own } => {
                        let done = match asked(&words, action, output, own.or_else(|| tab.clone()), is_aimed) {
                            Ok(asked) => {
                                let asked = Asked { script: script.clone(), ..asked };
                                self.perform(&label, &asked, &mut tab, &mut sites).await
                            }
                            Err(error) => Err(error),
                        };
                        answers.push(match done {
                            Ok(reply) => json!({ "id": id, "reply": reply }),
                            Err(error) => json!({ "id": id, "error": format!("{error:#}") }),
                        });
                    }
                }
            }
            next = Script { id: script, start: None, answers };
        };
        if let Some(why) = over.parse {
            bail!("{name} does not parse: {why}");
        }
        let tab = tab.or_else(|| over.tab.clone());
        self.ended(over, tab, sites).await
    }

    /// One step of a script.
    async fn perform(
        &self,
        label: &str,
        asked: &Asked,
        tab: &mut Option<String>,
        sites: &mut BTreeSet<String>,
    ) -> Result<Value> {
        let (reply, mut lines) = self.step(asked).await?;
        let action = &asked.action;
        if leaves_a_page(action) {
            lines.extend(self.passkeys_wait().await);
        }
        if let Action::Open { url, .. } | Action::Navigate { url } = action {
            // Both: the first can lead to another.
            sites.extend([url.as_str(), reply["url"].as_str().unwrap_or_default()].into_iter().filter_map(host));
        }
        let of = reply["tabId"].as_str().map(String::from);
        // The tab that a script was aimed at stays its own, but for the one that it asks for or opens. A tab named for
        // one step is for that step.
        let opens = matches!(action, Action::Open { .. }) && asked.tab.is_none() && tab.is_some();
        if opens || matches!(action, Action::Activate) {
            *tab = of.or(tab.take());
        }
        let is_read = matches!(
            action,
            Action::Snapshot(_)
                | Action::Get { .. }
                | Action::Evaluate { .. }
                | Action::Status
                | Action::Profiles
                | Action::Diagnostics { .. }
                | Action::Downloads
                | Action::Screenshot
                | Action::Activate
        );
        if !is_read && lines != ["✓ Done"] {
            println!("> {label}\n{}", lines.join("\n"));
        }
        Ok(reply)
    }

    async fn ended(&self, over: Over, tab: Option<String>, sites: BTreeSet<String>) -> Result<Ran> {
        let Over { steps, result, place, error, .. } = over;
        if let Some(why) = error {
            let place = place.unwrap_or_default();
            println!("✗ {place}: {why}");
            let look = Look { interactive: true, view: Some(Shown::Full), ..Look::default() };
            // So that the next call starts from there.
            if let Ok(page) = self.act(tab, Action::Snapshot(look)).await {
                let value = page.value.unwrap_or_default();
                let title = value["title"].as_str().or(page.title.as_deref());
                let url = value["url"].as_str().or(page.url.as_deref()).unwrap_or_default();
                println!("page now: {}  {url}\n{}", titled(title), told::text(&value["text"]));
            }
            return Err(Stopped { place, why }.into());
        }
        if let Some(result) = result {
            let lines = vec![told::text(&result)];
            return Ok(Ran { lines, value: json!({ "steps": steps, "result": result }), sites });
        }
        let page = self.tab_of(tab.as_deref()).await;
        let page =
            page.map(|page| format!("; the page is {}  {}", titled(page["title"].as_str()), told::text(&page["url"])));
        let line = format!("✓ {steps} {}{}", if steps == 1 { "step" } else { "steps" }, page.unwrap_or_default());
        Ok(Ran { lines: vec![line], value: json!({ "steps": steps }), sites })
    }

    /// This tab, or the current one, as the status tells it.
    pub(super) async fn tab_of(&self, tab: Option<&str>) -> Option<Value> {
        let status = self.act(None, Action::Status).await.ok()?.value?;
        let is_it = |one: &&Value| tab.map_or(one["active"] == true, |tab| one["tabId"] == tab);
        status["tabs"].as_array()?.iter().find(is_it).cloned()
    }
}

fn asked(
    words: &[String],
    action: Value,
    output: Option<String>,
    tab: Option<String>,
    is_aimed: bool,
) -> Result<Asked> {
    let mut asked = if action.is_null() {
        parse::read(words)?
    } else {
        Asked { action: typed::read(&action).map_err(Error::msg)?, tab: None, script: None, output, quiet: false }
    };
    let goes_there = match &asked.action {
        // One that asks for a new tab has it. Without a tab to begin in, the core knows which one is free: another
        // script may be in this one.
        Action::Open { reuse, profile, .. } => is_aimed && *reuse && profile.is_none(),
        _ => true,
    };
    if goes_there {
        asked.tab = asked.tab.or(tab);
    }
    // A script reads whole pages, and leaves what the agent last saw as it is.
    if let Action::Snapshot(look) = &mut asked.action {
        look.view = None;
    }
    Ok(asked)
}
