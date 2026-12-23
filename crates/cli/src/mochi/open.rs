//! `boite mochi open` and `boite mochi tidy`: what a mochi has in progress, one item at a time, and what the nights did
//! to its memory.

use super::{Typed, told, who, whole};
use crate::boite::{Boite, Said, word};
use anyhow::{Context, Result, bail};
use api::{
    Time,
    notebooks::{
        AddItem, AddItemParams, CloseItem, CloseItemParams, Item, ListItems, ListItemsParams, ListTidies, TidyNote,
        UndoParams, UndoTidy, UpdateItem, UpdateItemParams, Waits,
    },
};
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};

const ACTIONS: &str = "mochi open expects add, update, close or --waiting";

/// What the options left, which must be the text of the item: one that is not known is a mistake here.
fn check(boite: &Boite, typed: &Typed, takes: &str) -> Result<()> {
    match typed.words.iter().find(|word| word.starts_with("--")) {
        Some(word) => bail!("{} does not know {word}; it takes {takes}", boite.called),
        None => Ok(()),
    }
}

pub async fn list(boite: Boite) -> Result<Said> {
    if boite.args.words.first().is_some_and(|word| !word.starts_with("--")) {
        bail!("{ACTIONS}; boite mochi help lists them");
    }
    let typed = Typed::read(&boite, 0, &[], &["--waiting"])?;
    check(&boite, &typed, "--waiting")?;
    if !typed.words.is_empty() {
        bail!("{ACTIONS}, not {}", json!(typed.text()));
    }
    let waiting = typed.has("--waiting").then_some(true);
    let list = boite.call::<ListItems>(ListItemsParams { who: who(&boite)?, waiting }).await?;
    let none = match (list.exists, waiting) {
        (false, _) => "no list yet: boite mochi open add <text> starts it",
        (true, Some(_)) => "nothing waits for the user",
        (true, None) => "the list is empty",
    };
    told(json!({
        "list": list.path,
        "items": list.items.iter().map(line).collect::<Vec<_>>(),
        "waitingForUser": (list.waiting > 0).then_some(list.waiting),
        "none": list.items.is_empty().then_some(none),
    }))
}

/// As the file has it.
fn line(item: &Item) -> String {
    let field = |text: &str| text.replace('|', "/").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut line = format!("- [{}] {}: {}", item.id, word(&item.state), field(&item.text));
    let dates = [("opened", Some(&item.opened)), ("changed", Some(&item.changed)), ("due", item.due.as_ref())];
    let fields = [("blocked by:", item.blocked_by.as_ref()), ("see:", item.see.as_ref())];
    for (name, value) in dates.into_iter().chain(fields) {
        line += &value
            .filter(|value| !value.is_empty())
            .map(|value| format!(" | {name} {}", field(value)))
            .unwrap_or_default();
    }
    line + if item.stale == Some(true) { " | stale" } else { "" }
}

pub async fn add(boite: Boite) -> Result<Said> {
    let takes = [
        ("--waits", "user or other"),
        ("--due", "a day, YYYY-MM-DD"),
        ("--blocked", "what blocks it"),
        ("--see", "a thread, PR, file or URL"),
    ];
    let mut typed = Typed::read(&boite, 0, &takes, &[])?;
    check(&boite, &typed, "--waits, --due, --blocked, --see")?;
    let text = typed.text();
    if text.is_empty() {
        bail!("mochi open add needs the text of the item");
    }
    let waits = typed.take("--waits").map(|waits| person(&waits, "user or other")).transpose()?;
    let asked = AddItemParams {
        who: who(&boite)?,
        text,
        waits,
        due: typed.take("--due"),
        blocked_by: typed.take("--blocked"),
        see: typed.take("--see"),
    };
    let added = boite.call::<AddItem>(asked).await?;
    whole(&json!({ "added": added.item.id, "item": line(&added.item), "list": added.path, "items": added.count }))
}

fn person(waits: &str, one_of: &str) -> Result<Waits> {
    match waits {
        "user" => Ok(Waits::User),
        "other" => Ok(Waits::Other),
        _ => bail!("mochi open --waits takes {one_of}, not {}", json!(waits)),
    }
}

fn id(boite: &Boite) -> Result<String> {
    let id = boite.args.words.first().filter(|id| !id.is_empty() && !id.starts_with("--"));
    let missing = || format!("{} needs an item id (boite mochi open lists them)", boite.called);
    Ok(id.with_context(missing)?.clone())
}

pub async fn update(boite: Boite) -> Result<Said> {
    const WAITS: &str = "user, other or none (back in progress)";
    let id = id(&boite)?;
    let takes = [
        ("--waits", WAITS),
        ("--due", "a day, YYYY-MM-DD, or none"),
        ("--blocked", "what blocks it, or none"),
        ("--see", "a pointer, or none"),
    ];
    let mut typed = Typed::read(&boite, 1, &takes, &[])?;
    check(&boite, &typed, "--waits, --due, --blocked, --see")?;
    // `none` empties a field.
    let mut given = |option: &str| typed.take(option).map(|value| Some(value).filter(|value| value != "none"));
    let (waits, due, blocked_by, see) = (given("--waits"), given("--due"), given("--blocked"), given("--see"));
    let waits = waits.map(|waits| waits.map(|waits| person(&waits, WAITS)).transpose()).transpose()?;
    let text = Some(typed.text()).filter(|text| !text.is_empty());
    let asked = UpdateItemParams { who: who(&boite)?, id, text, waits, due, blocked_by, see };
    let updated = boite.call::<UpdateItem>(asked).await?;
    whole(&json!({ "updated": updated.item.id, "item": line(&updated.item) }))
}

pub async fn close(boite: Boite) -> Result<Said> {
    let id = id(&boite)?;
    let reason = Some(boite.args.words[1..].join(" ").trim().to_string()).filter(|reason| !reason.is_empty());
    let closed = boite.call::<CloseItem>(CloseItemParams { who: who(&boite)?, id, reason }).await?;
    whole(&json!({
        "closed": closed.item.id, "archive": closed.archive, "items": closed.count,
        "recall": "boite mochi recall finds it",
    }))
}

/// What the last nights did to the memory.
pub async fn tidy(boite: Boite) -> Result<Said> {
    if !boite.args.words.is_empty() {
        bail!("mochi tidy expects nothing or undo [<id>] [--force]");
    }
    let nights = boite.call::<ListTidies>(who(&boite)?).await?;
    let none = "no tidy yet: the first runs around 3 a.m. after a day the mochi spoke with the user";
    told(json!({
        "nightlyTidy": if nights.enabled { "on" } else { "off" },
        "running": nights.running.then_some(true),
        "notes": nights.notes.iter().map(night).collect::<Vec<_>>(),
        "none": nights.notes.is_empty().then_some(none),
    }))
}

fn night(TidyNote { at, status, note, files, backup, undone_at, usage }: &TidyNote) -> Value {
    let mut told = json!({ "at": local(*at), "id": at, "status": status, "note": note });
    if !files.is_empty() {
        told["files"] = json!(files);
    }
    match undone_at {
        Some(at) => told["undone"] = json!(local(*at)),
        None if backup.is_some() => told["undo"] = json!(format!("boite mochi tidy undo {}", at.0)),
        None => {}
    }
    if let Some(usage) = usage {
        told["tokens"] = json!({
            "input": usage.input_tokens, "output": usage.output_tokens,
            "cacheRead": usage.cache_read_tokens, "cacheWrite": usage.cache_write_tokens,
        });
        if let Some(cost) = usage.cost_usd_equivalent {
            told["costUsdEquivalent"] = json!(cost);
        }
    }
    told
}

/// On the clock of whoever reads it.
fn local(at: Time) -> String {
    let at = Timestamp::from_millisecond(at.0).unwrap_or_default().to_zoned(TimeZone::system());
    at.strftime("%Y-%m-%d %H:%M").to_string()
}

pub async fn undo(boite: Boite) -> Result<Said> {
    let typed = Typed::read(&boite, 0, &[], &["--force"])?;
    check(&boite, &typed, "--force")?;
    if typed.words.len() > 1 {
        bail!("mochi tidy undo takes one id at most, not {}", json!(typed.text()));
    }
    let at = typed.words.first().map(|at| at.parse().map(Time)).transpose();
    let at = at.ok().context("mochi tidy undo needs the id boite mochi tidy shows")?;
    let force = typed.has("--force").then_some(true);
    let undone = boite.call::<UndoTidy>(UndoParams { who: who(&boite)?, at, force }).await?;
    whole(&json!({ "undone": local(undone.at), "restored": undone.restored }))
}
