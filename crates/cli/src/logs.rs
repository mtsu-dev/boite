//! `boite logs`, `boite doctor` and `boite issue`: the log of Boite, as it is for its owner, without what is personal
//! for an agent, and how the computer stands.
//! The oldest line first, which is how a story reads.

use crate::{
    boite::{Boite, Said},
    usage,
};
use anyhow::{Context, Result};
use api::{
    Empty, Time,
    logs::{
        Drafted, Environment, Export, ExportParams, Issue, IssueParams, Level, Login, Logs, LogsParams, Query, Read,
        Record, Scope, Summarize, SummaryParams,
    },
    trace::KeepAwake,
};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::fs;

const LEVELS: &str = "debug, info, warn or error";
const ORIGINS: &str = "core, shell or ui";

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let args = &boite.args;
    // An agent reads less at once than the owner.
    let most = if boite.agent.is_some() { 500 } else { 1000 };
    let (limit, search) = (args.within("--limit", 1, most)?, args.text("--search").map(Into::into));
    let (since, origin, level) =
        (since(&boite)?, named(&boite, "--origin", ORIGINS)?, named(&boite, "--level", LEVELS)?);
    let min_level = named(&boite, "--min-level", LEVELS)?.or(Some(Level::Info));
    let records = if boite.agent.is_some() {
        if ["--level", "--turn", "--anonymize"].iter().any(|option| args.has(option)) {
            usage!(
                "--level, --turn and --anonymize are the owner's; an agent uses --min-level, --since, --search and --mine"
            );
        }
        let scope = if args.has("--mine") { Scope::Thread } else { Scope::App };
        let thread_id = Some(boite.thread()?);
        boite.call::<Logs>(LogsParams { thread_id, scope, limit, min_level, origin, since, search }).await?
    } else {
        if args.has("--mine") {
            usage!("--mine is for an agent: the owner has --thread <id>");
        }
        if level.is_some() && args.has("--min-level") {
            usage!("--level is that level alone, --min-level that one and those above: give one of them");
        }
        let (thread_id, turn_id) = (args.value("--thread")?, args.value("--turn")?);
        let (min_level, anonymize) = (min_level.filter(|_| level.is_none()), Some(args.has("--anonymize")));
        let sort = Query { min_level, level, origin, since, search, ..Query::default() };
        let query = Query { limit, thread_id, turn_id, anonymize, ..sort };
        boite.call::<Read>(query).await?
    };
    let mut lines: Vec<_> = records.iter().rev().map(Record::to_string).collect();
    if lines.is_empty() {
        lines.push("no records match".into());
    }
    Said::new(lines, &records)
}

pub async fn problems(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let asked = SummaryParams { thread_id: about(&boite)?, since: since(&boite)? };
    let summary = boite.call::<Summarize>(asked).await?;
    let count = |level| summary.counts.get(&level).copied().unwrap_or_default();
    let mut lines = vec![
        format!("since {}: {}", summary.since.precise(), told(count(Level::Error), count(Level::Warn))),
        machine(&summary.environment),
    ];
    if !summary.turn_problems.is_empty() {
        lines.push("cause             threads  recovered  failed  unknown".into());
    }
    lines.extend(summary.turn_problems.iter().map(|it| {
        format!("{:<17}  {:>7}  {:>9}  {:>6}  {:>7}", it.cause, it.threads, it.recovered, it.failed, it.unknown)
    }));
    if summary.problems.is_empty() {
        lines.push("problems: none".into());
    }
    lines.extend(summary.problems.iter().map(ToString::to_string));
    let troubled = summary.threads.iter().filter(|thread| thread.errors + thread.warnings > 0);
    lines.extend(troubled.map(|thread| format!("thread {thread}")));
    Said::new(lines, &summary)
}

/// How this computer stands, whatever went wrong.
pub async fn doctor(boite: Boite) -> Result<Said> {
    boite.owner_only("boite doctor")?;
    boite.no_more_than(0)?;
    let environment = boite.call::<Summarize>(SummaryParams::default()).await?.environment;
    let vigil = boite.call::<KeepAwake>(Empty {}).await?;
    let mut lines = vec![machine(&environment), vigil.to_string()];
    lines.extend(environment.providers.iter().map(|agent| format!("agent {agent}")));
    Said::new(lines, &json!({ "environment": environment, "keepAwake": vigil }))
}

fn machine(Environment { version, channel, platform, os_release, arch, .. }: &Environment) -> String {
    format!("boite {version} ({channel}) on {platform} {os_release} {arch}")
}

pub async fn export(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let focus_thread_id = boite.args.value("--focus")?;
    let asked = ExportParams { thread_id: about(&boite)?, since: since(&boite)?, focus_thread_id, limit: None };
    let made = boite.call::<Export>(asked).await?;
    let mut lines = vec![format!("records: {}", made.records), format!("bytes: {}", made.bytes)];
    lines.extend(made.path.iter().map(|path| format!("saved: {path}")));
    if let Some(out) = boite.args.text("--out") {
        fs::write(out, &made.text).with_context(|| format!("{out} cannot be written"))?;
        lines.push(format!("written: {out}"));
    }
    let mut value = api::to_value(&made)?;
    // It is in the file, and as long as a book.
    value.as_object_mut().map(|value| value.remove("text"));
    Said::new(lines, &value)
}

pub async fn draft(boite: Boite) -> Result<Said> {
    issue(boite, false).await
}

pub async fn submit(boite: Boite) -> Result<Said> {
    issue(boite, true).await
}

async fn issue(boite: Boite, submit: bool) -> Result<Said> {
    boite.no_more_than(0)?;
    let args = &boite.args;
    let Some(title) = args.own("--title") else { usage!("issue needs --title") };
    let description = match (args.text("--description"), args.text("--description-file")) {
        (Some(text), None) => text.into(),
        (None, Some(file)) => match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) => usage!("--description-file {file} cannot be read: {error}"),
        },
        (Some(_), Some(_)) => usage!("issue takes --description or --description-file, not both"),
        (None, None) => usage!("issue needs --description or --description-file"),
    };
    let asked = IssueParams {
        thread_id: about(&boite)?,
        title,
        description,
        include_logs: Some(!args.has("--no-logs")),
        submit: Some(submit),
    };
    let made = boite.call::<Issue>(asked).await?;
    let Drafted { repository, title, body, url, prefill_url, gh, error, export_path } = &made;
    let mut lines = match url {
        Some(url) => vec![format!("issue: {url}")],
        None => vec![format!("draft for {repository}, not sent: {title}\n\n{body}"), format!("open: {prefill_url}")],
    };
    lines.extend(error.iter().map(|error| format!("not sent: {error}")));
    if !submit && *gh == Login::Ready && boite.agent.is_none() {
        lines.push("send: the same with boite issue submit".into());
    }
    lines.extend(export_path.iter().map(|path| format!("log: {path}")));
    Said::new(lines, &made)
}

/// An agent asks for its own conversation, the owner for the one that is named, or for all.
fn about(boite: &Boite) -> Result<Option<api::ThreadId>> {
    if boite.agent.is_some() { boite.thread().map(Some) } else { boite.args.value("--thread") }
}

fn told(errors: usize, warnings: usize) -> String {
    format!("{errors} errors, {warnings} warnings")
}

/// One of the names a type has on the wire.
fn named<T: DeserializeOwned>(boite: &Boite, option: &str, names: &str) -> Result<Option<T>> {
    let read = |text: &str| api::from_value(&Value::String(text.into())).ok();
    boite.args.read_as(option, read, |_| format!("{option} expects {names}"))
}

fn since(boite: &Boite) -> Result<Option<Time>> {
    let read = |text: &str| moment(text, Time::now()).or_else(|| date(text));
    boite.args.read_as("--since", read, |text| format!("--since expects 30m, 2h, 1d or a date, got {text}"))
}

/// `30m`, `2h` or `1.5d` ago.
fn moment(text: &str, now: Time) -> Option<Time> {
    let (count, unit) = text.split_at(text.find(|letter: char| letter.is_ascii_alphabetic())?);
    let seconds = match &*unit.to_ascii_lowercase() {
        "s" => 1.0,
        "m" | "min" => 60.0,
        "h" => 3600.0,
        "d" => 86_400.0,
        _ => return None,
    };
    let ago = count.trim().parse::<f64>().ok().filter(|count| *count >= 0.0)? * seconds * 1000.0;
    Some(Time((now.0 - ago as i64).max(0)))
}

/// A date as the lines of a log have it. A day alone is one of theirs, an hour without its zone one of this computer.
fn date(text: &str) -> Option<Time> {
    let zone = || if text.contains(':') { TimeZone::system() } else { TimeZone::UTC };
    let here = || Some(text.parse::<DateTime>().ok()?.to_zoned(zone()).ok()?.timestamp());
    let at = text.parse::<Timestamp>().ok().or_else(here)?;
    Some(Time(at.as_millisecond().max(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_is_read_from_a_while_ago_or_from_a_date() {
        let now = Time(1_800_000_000_000);
        let ago = |text| moment(text, now).map(|at| now.0 - at.0);
        assert_eq!(
            ["90s", "30m", "5min", "2H", "1.5d"].map(ago),
            [90, 1800, 300, 7200, 129_600].map(|s| Some(s * 1000))
        );
        assert_eq!((moment("30000d", now), ago("2 weeks"), ago("-1h"), ago("h")), (Some(Time(0)), None, None, None));
        let line = Time(1_798_106_400_120);
        assert_eq!((date(&line.precise()), date(&line.iso())), (Some(line), Some(Time(1_798_106_400_000))));
        assert_eq!(date("2026-12-24").map(Time::iso), Some("2026-12-24T00:00:00Z".into()));
        assert!(date("2026-12-24T10:00").is_some() && date("yesterday").is_none());
    }
}
