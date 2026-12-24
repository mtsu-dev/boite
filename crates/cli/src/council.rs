//! `boite delegate council`: several models answer one request, each alone and read-only, with a score out of 10.

use crate::{
    args::listed,
    boite::{Boite, Said},
    delegate::one_line,
    usage,
};
use anyhow::Result;
use api::{
    Time,
    council::{
        Again, AgainParams, Council, LONGEST, MEMBERS, Member, OwnParams, REQUEST, ROLE, Start, StartParams, Status,
        Stop, Table,
    },
};
use serde_json::json;
use std::{collections::BTreeMap, fs, path};

pub const USAGE: &str = "boite delegate council \"<request>\"|--request-file <path> \
    [--models <provider/model>[:<effort>],<provider/model>[:<effort>][,...]] [--effort <level>] \
    [--role <member>=<text>]... [--timeout <minutes per round>]; \
    boite delegate council again <id> [\"<what changed>\"] [--send-changes] [--request-file <path>]; \
    boite delegate council table <id>";
const AGAIN: &str = "delegate council again needs a council id: boite delegate council again <id> \
    [\"<what changed>\"] [--send-changes] [--request-file <path>]";
const FOLLOWS: &str = "The user follows it in the salon. The answers come back to you as one message: keep working or \
    end your turn; do not poll.";

pub async fn start(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.join(" ").trim().to_string();
    let request = match (typed.is_empty(), file(&boite)?) {
        (false, Some(_)) => usage!("delegate council takes the request as text or as --request-file, not both"),
        (true, None) => usage!("delegate council needs a request: {USAGE}"),
        (true, Some(request)) => request,
        (false, None) => typed,
    };
    let count = request.chars().count();
    if count > REQUEST {
        usage!("the request holds {count} characters; the limit is {REQUEST}");
    }
    let models: Option<Vec<_>> = boite.args.text("--models").map(|models| listed(models).map(String::from).collect());
    if models.as_ref().is_some_and(|models| !MEMBERS.contains(&models.len())) {
        let (least, most) = (MEMBERS.start(), MEMBERS.end());
        usage!("--models needs {least} to {most} routes from boite delegate models, comma-separated");
    }
    let asked = StartParams {
        thread_id: boite.thread()?,
        request,
        models,
        effort: boite.args.text("--effort").map(String::from),
        roles: roles(boite.args.all("--role"))?,
        timeout_minutes: minutes(&boite)?,
        request_id: Some(boite.request_id()),
    };
    let council = boite.call::<Start>(asked).await?;
    let member = |member: &Member| {
        let role = member.role.as_ref().map(|role| json!(role).to_string());
        let route = [Some(format!("{}/{}", member.provider_id, member.model)), member.effort.clone(), role];
        format!("{} ({})", member.name, route.into_iter().flatten().collect::<Vec<_>>().join(", "))
    };
    let mut lines = vec![
        format!("council: {}", council.id),
        format!("salon: {}", council.salon_thread_id),
        format!("members: {}", council.members.iter().map(member).collect::<Vec<_>>().join(", ")),
        format!("round: {}, {} minutes at most", council.round, council.timeout_minutes),
    ];
    lines.extend(council.warnings.iter().map(|warning| format!("note: {warning}")));
    lines.push(format!(
        "{FOLLOWS} boite delegate council again {0} starts one more round; boite delegate stop {0} ends the council.",
        council.id
    ));
    Said::new(lines, &council)
}

pub async fn again(boite: Boite) -> Result<Said> {
    let Some(council_id) = boite.args.words.first().cloned() else { usage!("{AGAIN}") };
    let changes = Some(boite.args.words[1..].join(" ").trim().to_string()).filter(|changes| !changes.is_empty());
    let send_changes = boite.args.has("--send-changes");
    if send_changes && changes.is_none() {
        usage!("--send-changes sends the members what changed: say it after the council id");
    }
    if let Some(count) = changes.as_ref().map(|changes| changes.chars().count()).filter(|count| *count > REQUEST) {
        usage!("what changed holds {count} characters; the limit is {REQUEST}");
    }
    let (thread_id, request, request_id) = (Some(boite.thread()?), file(&boite)?, Some(boite.request_id()));
    let new = if request.is_some() { ", on the new request" } else { "" };
    let told = if send_changes { ", told what changed" } else { "" };
    let asked = AgainParams { council_id, changes, request, send_changes, thread_id, request_id };
    let council = boite.call::<Again>(asked).await?;
    let round = format!("round: {}, the same members reviewing from zero{new}{told}", council.round);
    Said::new([format!("council: {}", council.id), round, FOLLOWS.into()], &council)
}

pub async fn table(boite: Boite) -> Result<Said> {
    let [council_id] = &boite.args.words[..] else {
        usage!("delegate council table needs a council id: boite delegate council table <id>");
    };
    let council_id = council_id.clone();
    let scores = boite.call::<Table>(OwnParams { council_id, thread_id: Some(boite.thread()?) }).await?;
    Said::new([scores.table.clone()], &scores)
}

/// `boite delegate stop` with the id of a council.
pub async fn stop(boite: &Boite, council_id: String) -> Result<Said> {
    let council = boite.call::<Stop>(OwnParams { council_id, thread_id: Some(boite.thread()?) }).await?;
    Said::new([format!("council: {}", council.id), format!("status: {}", council.status.word())], &council)
}

/// A council as `boite delegate list` shows it, among the subagents.
pub fn row(council: &Council, now: Time) -> String {
    let state = match council.status {
        Status::Running => format!("running round {}", council.round),
        Status::Waiting if council.delivered => format!("waiting after round {}", council.round),
        Status::Waiting => format!("waiting after round {} (answers on their way)", council.round),
        over => over.word().into(),
    };
    let member =
        |member: &Member| member.route() + &member.brief().map(|role| format!(" ({role})")).unwrap_or_default();
    format!(
        "{} council {state} {} {} {}",
        council.id,
        // Rounded, as a round is counted in minutes.
        format_args!("{}m", ((council.finished_at.unwrap_or(now).0 - council.created_at.0).max(0) + 30_000) / 60_000),
        council.members.iter().map(member).collect::<Vec<_>>().join(","),
        json!(one_line(&council.request, usize::MAX).chars().take(120).collect::<String>())
    )
}

/// A request that is kept in a file.
fn file(boite: &Boite) -> Result<Option<String>> {
    let Some(path) = boite.args.text("--request-file") else { return Ok(None) };
    let file = path::absolute(path).unwrap_or_else(|_| path.into());
    let file = file.display();
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => usage!("--request-file {file}: {error}"),
    };
    let Ok(text) = String::from_utf8(bytes) else { usage!("--request-file {file}: expected UTF-8 text") };
    match text.trim().chars().count() {
        0 => usage!("--request-file {file}: the file is empty"),
        count if count > REQUEST => usage!("--request-file {file}: {count} characters; the limit is {REQUEST}"),
        _ => Ok(Some(text.trim().into())),
    }
}

/// How long a round may take.
fn minutes(boite: &Boite) -> Result<Option<u32>> {
    let Some(typed) = boite.args.text("--timeout") else { return Ok(None) };
    match typed.parse() {
        Ok(minutes) if (1..=LONGEST).contains(&minutes) => Ok(Some(minutes)),
        _ => usage!("--timeout needs a whole number from 1 to {LONGEST}, got {typed}"),
    }
}

/// Each `<member>=<text>`, by the member as `--models` has it.
fn roles<'a>(typed: impl Iterator<Item = &'a str>) -> Result<Option<BTreeMap<String, String>>> {
    let mut roles = BTreeMap::new();
    for role in typed {
        let (member, text) =
            role.split_once('=').map(|(member, text)| (member.trim(), text.trim())).unwrap_or_default();
        if member.is_empty() || text.is_empty() {
            usage!("--role needs <member>=<text>, the member as --models writes it; got {role}");
        }
        if roles.keys().any(|named: &String| named.eq_ignore_ascii_case(member)) {
            usage!("--role names {member} twice");
        }
        if text.chars().count() > ROLE {
            usage!("--role {member}: {} characters; the limit is {ROLE}", text.chars().count());
        }
        roles.insert(member.into(), text.into());
    }
    Ok(Some(roles).filter(|roles| !roles.is_empty()))
}
