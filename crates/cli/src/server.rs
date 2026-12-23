//! `boite server`: the updates of the core. And `boite journal-check`, for whoever repairs one.

use crate::{
    boite::{Boite, Said, word},
    usage,
};
use anyhow::{Result, bail};
use api::{
    Empty, Refresh,
    update::{Cancel, Channel, Follow, FollowParams, Get, Install, InstallParams, Mode, MoveInstall, Phase, Status},
};
use serde::Deserialize;
use serde_json::{Value, json};

const CONFIRM: &str = "Nightly builds are unstable and meant for developers and testers; back up the data directory, \
    then confirm with boite server channel nightly --yes";
const NOT_HERE: &str = "Automatic server updates need a standalone Linux systemd user installation or the managed \
    Android server; see docs/internals/server.md";

pub async fn check(boite: Boite) -> Result<Said> {
    let status = boite.call::<Get>(Refresh { refresh: true }).await?;
    Said::new(lines(&status), &status)
}

pub async fn cancel(boite: Boite) -> Result<Said> {
    let status = boite.call::<Cancel>(Empty {}).await?;
    Said::new(lines(&status), &status)
}

pub async fn update(boite: Boite) -> Result<Said> {
    let status = boite.call::<Get>(Refresh { refresh: true }).await?;
    // With a version, it is an offer that still tells what stopped the last try.
    if status.phase == Phase::Error && status.version.is_none() {
        bail!(status.error.unwrap_or_else(|| "Server update check failed".into()));
    }
    if !matches!(status.mode, Mode::Systemd | Mode::Android) {
        bail!(NOT_HERE);
    }
    let Status { phase: phase @ (Phase::Available | Phase::Error), version: Some(version), error, .. } = status else {
        return Said::new(lines(&status), &status);
    };
    let begun = boite.call::<Install>(InstallParams { version }).await?;
    let said = Said::new(lines(&begun), &begun)?;
    let failure = error.filter(|_| phase == Phase::Error);
    Ok(Said { errors: failure.map(|why| format!("the last attempt failed: {why}\n")).unwrap_or_default(), ..said })
}

pub async fn channel(boite: Boite) -> Result<Said> {
    let words: Vec<_> = boite.args.words.iter().map(String::as_str).collect();
    let status = match words[..] {
        [] => boite.call::<Get>(Refresh::default()).await?,
        ["nightly"] if !boite.args.has("--yes") => usage!("{CONFIRM}"),
        ["nightly"] => boite.call::<Follow>(FollowParams { channel: Channel::Nightly, consent: true }).await?,
        ["stable"] => boite.call::<Follow>(FollowParams { channel: Channel::Stable, consent: false }).await?,
        _ => usage!("server channel expects stable or nightly"),
    };
    let moved =
        status.moved_to_release.as_ref().map(|moved| format!("moved to release: {} from {}", moved.at, moved.from));
    Said::new(lines(&status).into_iter().chain(moved), &status)
}

fn lines(status: &Status) -> Vec<String> {
    let channel = word(&status.channel);
    let mut lines = vec![
        format!("server: {}", status.current_version),
        format!("channel: {channel}"),
        format!("update: {}", word(&status.phase)),
    ];
    if let Some(version) = &status.version {
        lines.push(format!("version: {version}"));
        if let Some(blocked) = status.blocked.as_ref().filter(|_| status.phase == Phase::Blocked) {
            lines.push(format!(
                "blocked: {version} reads journal schema {}, older than this server's data ({}); it waits for a build \
                 of the {channel} channel that reads it",
                blocked.schema, blocked.data
            ));
        }
    }
    if let Some(pending) = &status.pending_move {
        let how = match pending.install {
            MoveInstall::Auto => "installs by itself",
            MoveInstall::Held => "install it with boite server update",
            MoveInstall::Waits => "waits for a release that keeps the channel",
        };
        lines.push(format!("moving to release: from {}, {how}", pending.moved.from));
    }
    lines.extend(status.error.as_ref().map(|error| format!("error: {error}")));
    lines
}

/// What a page of the rows of the store has that does not hold together.
#[derive(Deserialize)]
struct Checked {
    checked: u64,
    issues: Vec<Issue>,
    cursor: Option<Cursor>,
    truncated: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issue {
    table: String,
    row_id: i64,
    code: String,
    field: String,
    expected: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    table: String,
    after_rowid: i64,
}

pub async fn journal(boite: Boite) -> Result<Said> {
    let cursor = match &boite.args.words[..] {
        [] => Value::Null,
        [table, row] => json!({ "table": table, "afterRowid": row.parse::<i64>().ok() }),
        _ => usage!("journal-check expects no arguments or a cursor table and rowid"),
    };
    let limit = boite.args.value("--limit")?.unwrap_or(100);
    if limit > 200 {
        usage!("journal-check takes --limit up to 200");
    }
    let answer = boite.raw("journal.inspect", json!({ "cursor": cursor, "limit": limit })).await?;
    let Checked { checked, issues, cursor, truncated } = serde_json::from_value(answer.clone())?;
    let more = if truncated { "yes" } else { "no" };
    let first = format!("checked: {checked}; issues: {}; more: {more}", issues.len());
    let told = issues.iter().map(|Issue { table, row_id, code, field, expected }| {
        format!("{table} row {row_id}: {code} ({field}: {expected})")
    });
    let next = cursor.map(|next| format!("next: boite journal-check {} {}", next.table, next.after_rowid));
    Said::new([first].into_iter().chain(told).chain(next), &answer)
}
