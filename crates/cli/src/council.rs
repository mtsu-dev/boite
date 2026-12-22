//! `boite delegate council`: several models answer one request, each alone and read-only, with a score out of 10.

use crate::{
    commands::{Boite, Said},
    delegate::{elapsed, one_line, request},
};
use anyhow::{Context, Result, bail};
use api::{
    Time,
    council::{Again, AgainParams, Council, Member, OwnParams, REQUEST, Start, StartParams, Status, Stop, Table},
};
use serde_json::json;
use std::{collections::BTreeMap, fs};

const FOLLOWS: &str = "The user follows it in the salon. The answers come back to you as one message: keep working or \
    end your turn; do not poll.";

pub async fn start(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.join(" ").trim().to_string();
    let request = match (typed.is_empty(), file(&boite)?) {
        (false, Some(_)) => bail!("delegate council takes the request as text or as --request-file, not both"),
        (true, None) => bail!("delegate council needs a request, as text or as --request-file <path>"),
        (true, Some(request)) => request,
        (false, None) => typed,
    };
    let list = |models: &str| models.split(',').map(str::trim).filter(|it| !it.is_empty()).map(String::from).collect();
    let asked = StartParams {
        thread_id: boite.thread()?,
        request,
        models: boite.args.text("--models").map(list),
        effort: boite.args.text("--effort").map(String::from),
        roles: roles(boite.args.all("--role"))?,
        timeout_minutes: boite.args.value("--timeout")?,
        request_id: Some(self::request(&boite)),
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
    let council_id = boite.word(0, "a council id: boite delegate council again <id>")?.to_string();
    let changes = Some(boite.args.words[1..].join(" ").trim().to_string()).filter(|changes| !changes.is_empty());
    let send_changes = boite.args.has("--send-changes");
    if send_changes && changes.is_none() {
        bail!("--send-changes sends the members what changed: say it after the council id");
    }
    let (thread_id, request, request_id) = (Some(boite.thread()?), file(&boite)?, Some(request(&boite)));
    let new = if request.is_some() { ", on the new request" } else { "" };
    let told = if send_changes { ", told what changed" } else { "" };
    let asked = AgainParams { council_id, changes, request, send_changes, thread_id, request_id };
    let council = boite.call::<Again>(asked).await?;
    let round = format!("round: {}, the same members reviewing from zero{new}{told}", council.round);
    Said::new([format!("council: {}", council.id), round, FOLLOWS.into()], &council)
}

pub async fn table(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let council_id = boite.word(0, "a council id: boite delegate council table <id>")?.to_string();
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
        elapsed(council.created_at, council.finished_at.unwrap_or(now)),
        council.members.iter().map(member).collect::<Vec<_>>().join(","),
        json!(one_line(&council.request, 120))
    )
}

/// A request that is kept in a file.
fn file(boite: &Boite) -> Result<Option<String>> {
    let Some(path) = boite.args.text("--request-file") else { return Ok(None) };
    let text = fs::read_to_string(path).with_context(|| format!("--request-file {path}"))?;
    match text.trim().chars().count() {
        0 => bail!("--request-file {path}: the file is empty"),
        count if count > REQUEST => bail!("--request-file {path}: {count} characters; the limit is {REQUEST}"),
        _ => Ok(Some(text.trim().into())),
    }
}

/// Each `<member>=<text>`, by the member as `--models` has it.
fn roles<'a>(typed: impl Iterator<Item = &'a str>) -> Result<Option<BTreeMap<String, String>>> {
    let mut roles = BTreeMap::new();
    for role in typed {
        let (member, text) =
            role.split_once('=').map(|(member, text)| (member.trim(), text.trim())).unwrap_or_default();
        if member.is_empty() || text.is_empty() {
            bail!("--role needs <member>=<text>, the member as --models writes it; got {role}");
        }
        if roles.insert(member.to_lowercase(), text.to_string()).is_some() {
            bail!("--role names {member} twice");
        }
    }
    Ok(Some(roles).filter(|roles| !roles.is_empty()))
}
