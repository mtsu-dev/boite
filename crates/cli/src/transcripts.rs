//! `boite transcripts`: the packed conversations, for whoever looks into what was done. The sandbox of an agent does
//! not hold the folder they are in.

use crate::{
    args::listed,
    boite::{Boite, Said},
    usage,
};
use anyhow::Result;
use api::{
    Time,
    transcripts::{Failures, FailuresParams, List, ListParams, Open, OpenParams, Packed},
};

pub async fn list(boite: Boite) -> Result<Said> {
    if !boite.args.words.is_empty() {
        usage!("transcripts list takes flags only");
    }
    let asked = ListParams {
        thread_id: boite.agent,
        query: boite.args.text("--query").map(Into::into),
        limit: boite.args.value("--limit")?,
    };
    let found = boite.call::<List>(asked).await?;
    let none = found.is_empty().then(|| "no archived conversation".to_string());
    Said::new(found.iter().map(row).chain(none), &found)
}

pub async fn failures(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let asked = FailuresParams {
        thread_id: boite.agent,
        conversation: boite.args.words.first().cloned(),
        query: boite.args.text("--query").map(Into::into),
        limit: boite.args.value("--limit")?,
    };
    let found = boite.call::<Failures>(asked).await?;
    let rows = found.iter().map(|one| {
        let (at, tool) = (one.at.map_or("-".into(), Time::iso), one.tool.as_ref().map(|tool| format!(" {tool}")));
        let (tool, text) = (tool.unwrap_or_default(), line(&one.text, 200));
        format!("{at}  {} {}:{}  {}{tool}: {text}", one.thread_id, one.session_id, one.line, one.kind)
    });
    let none = found.is_empty().then(|| "no failure matches".to_string());
    Said::new(rows.chain(none), &found)
}

pub async fn read(boite: Boite) -> Result<Said> {
    boite.no_more_than(1)?;
    let args = &boite.args;
    let conversation = boite.word(0, "a conversation: boite transcripts has them")?.to_string();
    let asked = OpenParams {
        thread_id: boite.agent,
        conversation: conversation.clone(),
        session_id: args.text("--session").map(Into::into),
        after: args.read_as("--after", |line| line.parse().ok(), |_| "--after needs a whole number".into())?,
        kinds: args.text("--kinds").map(|kinds| listed(kinds).map(Into::into).collect()),
        query: args.text("--query").map(Into::into),
        limit: args.value("--limit")?,
    };
    let page = boite.call::<Open>(asked).await?;
    let Some(session) = &page.session_id else {
        return Said::new([format!("no archived session for {conversation}")], &page);
    };
    let last = match page.next {
        Some(next) => format!("more: boite transcripts read {conversation} --session {session} --after {next}"),
        None => {
            let others = page.sessions.iter().filter(|other| *other != session);
            let others = others.map(|other| format!("--session {other}")).collect::<Vec<_>>().join(", ");
            format!("end of session {session}{}{others}", if others.is_empty() { "" } else { "; other sessions: " })
        }
    };
    let rows = page.records.iter().map(|record| format!("{}\t{}", record.line, record.record));
    Said::new(rows.chain([last]), &page)
}

fn row(one: &Packed) -> String {
    let day = |at: Time| at.iso().chars().take(10).collect::<String>();
    let deleted = one.deleted_at.map(|at| format!(" deleted {}", day(at))).unwrap_or_default();
    format!(
        "{}  {}{deleted}  {} sessions, {} records, {}, {} failures  {}",
        one.thread_id,
        one.updated_at.map_or("-".into(), day),
        one.sessions,
        one.records,
        size(one.bytes),
        one.failures,
        line(&one.title, 80),
    )
}

fn size(bytes: u64) -> String {
    match bytes as f64 {
        bytes if bytes < f64::from(1 << 20) => format!("{} KiB", (bytes / 1024.0).round().max(1.0)),
        bytes => format!("{:.1} MiB", bytes / f64::from(1 << 20)),
    }
}

/// The start of a text, on one line.
fn line(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}
