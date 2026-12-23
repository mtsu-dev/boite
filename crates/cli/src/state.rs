//! `boite state`: what the user sees in the app, one page at a time, or the most of each.

use crate::{
    boite::{Boite, Said},
    settings,
};
use anyhow::{Result, bail};
use api::{
    Time,
    agent::{
        AgentStands, AppUpdate, Domain, InboxRow, Kind, Limit, Machine, Reading, Section, State, StateParams, Summary,
        Task, Updates, Version, Way,
    },
};
use serde_json::{Value, json};

const USAGE: &str =
    "usage: boite state [settings [page|key]|limits|machines|updates|inbox|tasks|version|route] [--json]";

pub async fn read(mut boite: Boite) -> Result<Said> {
    let wanted = boite.args.words.first().cloned().unwrap_or("summary".into());
    if wanted == "settings" {
        boite.args.words.remove(0);
        return settings::list(boite).await;
    }
    let Ok(domain) = serde_json::from_value::<Domain>(json!(wanted)) else { bail!(USAGE) };
    if boite.args.words.len() > 1 {
        bail!(USAGE);
    }
    let reading = boite.call::<State>(StateParams { thread_id: boite.thread().ok(), domain }).await?;
    let mut value = json!(reading);
    match &reading {
        // It is about this machine only, which its name does not say.
        Reading::Inbox { .. } => value["scope"] = "local".into(),
        Reading::Summary { summary: Summary { machines, .. } } => {
            value["summary"]["inbox"]["scope"] = "local".into();
            value["summary"]["machines"] = json!({
                "answeredSinceStart": machines.online - 1,
                "totalPeers": machines.total - 1,
                "devices": machines.devices,
            });
        }
        _ => {}
    }
    Said::new(lines(&reading), &value)
}

fn lines(reading: &Reading) -> Vec<String> {
    fn all<T>(rows: &[T], none: &str, line: fn(&T) -> String) -> Vec<String> {
        if rows.is_empty() { vec![none.into()] } else { rows.iter().map(line).collect() }
    }
    match reading {
        Reading::Summary { summary } => sum(summary),
        Reading::Limits { limits } => all(limits, "limits: no account reports a quota", limit),
        Reading::Machines { machines } => machines.iter().map(machine).collect(),
        Reading::Updates { updates } => about_updates(updates),
        Reading::Inbox { inbox } if inbox.is_empty() => vec!["inbox on this machine: nothing needs the user".into()],
        Reading::Inbox { inbox } => {
            ["inbox on this machine:".into()].into_iter().chain(inbox.iter().map(row)).collect()
        }
        Reading::Tasks { tasks } => all(tasks, "tasks: no agent process runs", task),
        Reading::Version { version } => about_version(version),
        Reading::Route { route } => way(route),
    }
}

/// The word that a value is on the wire.
fn word(value: impl serde::Serialize) -> String {
    match json!(value) {
        Value::String(word) => word,
        other => other.to_string(),
    }
}

fn when(at: Option<Time>) -> String {
    at.map_or("never".into(), Time::iso)
}

fn memory(bytes: u64) -> String {
    format!("{} MB", (bytes + (1 << 19)) >> 20)
}

/// What may be missing, between what comes before it and after it.
fn maybe(before: &str, text: Option<impl AsRef<str>>, after: &str) -> String {
    let text = text.as_ref().map(AsRef::as_ref).filter(|text| !text.is_empty());
    text.map(|text| format!("{before}{text}{after}")).unwrap_or_default()
}

fn about_version(version: &Version) -> Vec<String> {
    let track = maybe(" (updates: ", version.track.map(word), ")");
    vec![
        format!("version: {}", version.version),
        format!("channel: {}{track}", version.channel),
        format!("platform: {} {}", version.platform, version.arch),
        format!("build: {}{}", version.build, maybe(", Bun ", version.bun.as_ref(), "")),
    ]
}

fn limit(limit: &Limit) -> String {
    let window = |window: &api::agent::Window| {
        let resets = maybe(" resets ", window.resets_at.map(Time::iso), "");
        format!("{} {:.0}%{resets}", window.label, window.used_percent)
    };
    let windows = limit.windows.iter().map(window).collect::<Vec<_>>().join("; ");
    format!(
        "{} {:?}: {}{}{}{} (read {})",
        limit.provider,
        limit.account,
        word(limit.status),
        if limit.gateway { " via gateway" } else { "" },
        maybe(", ", Some(windows), ""),
        maybe(" [", limit.error.as_ref(), "]"),
        when(limit.checked_at),
    )
}

fn machine(machine: &Machine) -> String {
    let version = maybe(", ", machine.version.as_ref(), "");
    match machine.kind {
        Kind::Device if machine.current == Some(true) => format!("device {:?}: connected now{version}", machine.name),
        Kind::Device => format!("device {:?}: last seen {}{version}", machine.name, when(machine.last_seen_at)),
        Kind::Machine => {
            let stands = match machine.reached {
                _ if machine.own => "this machine, online",
                Some(true) => "answered since this core started",
                _ => "has not answered since this core started",
            };
            format!("machine {:?}: {stands}{}{version}", machine.name, maybe(", ", machine.os.as_ref(), ""))
        }
    }
}

fn about_updates(updates: &Updates) -> Vec<String> {
    let app = |name: &str, update: &AppUpdate| {
        let version = maybe(" ", update.version.as_ref(), "");
        format!("{name}: {}{version}{}", word(update.phase), maybe(" [", update.error.as_ref(), "]"))
    };
    let agent = |agent: &AgentStands| {
        let offered = maybe(" -> ", agent.available.as_ref().filter(|_| agent.offered), " available");
        let (state, route) = (word(agent.state), word(agent.route));
        let installed = agent.installed.as_deref().unwrap_or("unknown");
        let error = maybe(" [", agent.error.as_ref(), "]");
        format!("{}: {installed}{offered}, {state} ({route}){error}", agent.provider)
    };
    let mut lines = vec![format!("version: {} ({})", updates.version, updates.channel)];
    lines.extend(updates.server.as_ref().map(|update| app("server update", update)));
    lines.extend(updates.desktop.as_ref().map(|update| app("desktop update", update)));
    if updates.agents.is_empty() {
        lines.push("agents: none installed".into());
    }
    lines.extend(updates.agents.iter().map(agent));
    lines
}

fn row(row: &InboxRow) -> String {
    let nested = if row.nested { "  under the row above: " } else { "" };
    let section = if row.section == Section::Needs { "needs you" } else { "update" };
    let project = maybe(" in ", row.project.as_ref(), "");
    let (id, kind, title, at) = (row.thread_id, word(row.kind), &row.title, row.at.iso());
    format!("{nested}{id} {section}: {kind}, {title:?}{project} ({at})")
}

fn task(task: &Task) -> String {
    let Task { thread_id, title, processes, cpu_percent, .. } = task;
    let (memory, status) = (memory(task.memory_bytes), word(task.status));
    format!("{thread_id} {title:?}: {processes} processes, {memory}, {cpu_percent:.0}% CPU ({status})")
}

fn way(route: &Way) -> Vec<String> {
    let gateway = match &route.gateway {
        None => "route: no subscription gateway; every agent reaches its provider directly".into(),
        Some(gateway) => {
            let state = if gateway.enabled { "in use" } else { "configured, off" };
            format!("route: {} {state} ({}, {})", gateway.name, word(gateway.mode), gateway.origin)
        }
    };
    let served: Vec<_> = route.providers.iter().filter(|it| it.via_gateway).map(|it| &*it.id).collect();
    vec![gateway, format!("through it: {}", if served.is_empty() { "none".into() } else { served.join(", ") })]
}

fn sum(sum: &Summary) -> Vec<String> {
    let Summary { version, route, machines, updates, inbox, limits, tasks } = sum;
    let gateway = route.gateway.as_ref().map(|name| format!("{name} for {} providers", route.providers));
    let highest = limits
        .highest
        .as_ref()
        .map(|it| format!(", highest {} {:?} {} {:.0}%", it.provider, it.account, it.label, it.used_percent));
    vec![
        format!("version: {} ({}, {})", version.version, version.channel, version.platform),
        format!("route: {}", gateway.unwrap_or("direct, no gateway".into())),
        format!(
            "machines: this machine online, {}/{} other machines answered since this core started, {} paired devices",
            machines.online - 1,
            machines.total - 1,
            machines.devices
        ),
        format!("updates: {} failing, {} available", updates.failing, updates.available),
        format!("inbox on this machine: {} need the user, {} updates", inbox.needs, inbox.updates),
        format!("limits: {} accounts{}", limits.accounts, highest.unwrap_or_default()),
        format!("tasks: {} processes, {}", tasks.processes, memory(tasks.memory_bytes)),
    ]
}
