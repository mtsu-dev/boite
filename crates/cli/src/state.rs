//! `boite state`: what the user sees in the app, for an agent that is asked about it.

use crate::{
    boite::{Boite, Said, word},
    settings, usage,
};
use anyhow::Result;
use api::{
    Time,
    agent::{
        AgentStands, AppUpdate, Domain, InboxRow, Kind, Limit, Machine, Reading, Section, State, StateParams, Summary,
        Task, Updates, Version, Way,
    },
};
use serde::Deserialize;
use serde_json::json;

const USAGE: &str =
    "usage: boite state [settings [page|key]|limits|machines|updates|inbox|tasks|version|route] [--json]";

pub async fn state(boite: Boite) -> Result<Said> {
    let words = &boite.args.words;
    let wanted = words.first().map_or("summary", String::as_str);
    if wanted == "settings" && words.len() <= 2 {
        return settings::explained(&boite, words.get(1).map(String::as_str)).await;
    }
    let Some(domain) = Domain::deserialize(json!(wanted)).ok().filter(|_| words.len() <= 1) else {
        usage!("{USAGE}");
    };
    let reading = boite.call::<State>(StateParams { thread_id: boite.thread, domain }).await?;
    let mut value = api::to_value(&reading)?;
    match &reading {
        Reading::Inbox { .. } => value["scope"] = json!("local"),
        Reading::Summary { summary } => {
            let others = summary.machines;
            value["summary"]["machines"] = json!({
                "answeredSinceStart": others.online - 1, "totalPeers": others.total - 1, "devices": others.devices,
            });
            value["summary"]["inbox"]["scope"] = json!("local");
        }
        Reading::Limits { .. }
        | Reading::Machines { .. }
        | Reading::Updates { .. }
        | Reading::Tasks { .. }
        | Reading::Version { .. }
        | Reading::Route { .. } => {}
    }
    Said::new(lines(&reading), &value)
}

fn lines(reading: &Reading) -> Vec<String> {
    let or = |lines: Vec<String>, none: &str| if lines.is_empty() { vec![none.into()] } else { lines };
    match reading {
        Reading::Version { version } => version_lines(version),
        Reading::Limits { limits } => or(limits.iter().map(limit).collect(), "limits: no account reports a quota"),
        Reading::Machines { machines } => machines.iter().map(machine).collect(),
        Reading::Updates { updates } => update_lines(updates),
        Reading::Inbox { inbox } if inbox.is_empty() => vec!["inbox on this machine: nothing needs the user".into()],
        Reading::Inbox { inbox } => {
            ["inbox on this machine:".into()].into_iter().chain(inbox.iter().map(event)).collect()
        }
        Reading::Tasks { tasks } => or(tasks.iter().map(task).collect(), "tasks: no agent process runs"),
        Reading::Route { route } => route_lines(route),
        Reading::Summary { summary } => summary_lines(summary),
    }
}

fn when(at: Option<Time>) -> String {
    let Some(at) = at else { return "never".into() };
    let text = at.iso();
    text.split_once('.').map_or(text.clone(), |(seconds, _)| format!("{seconds}Z"))
}

fn memory(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / f64::from(1 << 20)).round())
}

/// What follows only when there is something.
fn after(before: &str, text: Option<&String>, end: &str) -> String {
    text.filter(|text| !text.is_empty()).map(|text| format!("{before}{text}{end}")).unwrap_or_default()
}

fn version_lines(Version { version, channel, track, platform, arch, build, bun }: &Version) -> Vec<String> {
    vec![
        format!("version: {version}"),
        format!("channel: {channel}{}", after(" (updates: ", track.as_ref().map(word).as_ref(), ")")),
        format!("platform: {platform} {arch}"),
        format!("build: {build}{}", after(", Bun ", bun.as_ref(), "")),
    ]
}

fn limit(limit: &Limit) -> String {
    let bars = limit.windows.iter().map(|bar| {
        let resets = bar.resets_at.map(|at| format!(" resets {}", when(Some(at)))).unwrap_or_default();
        format!("{} {}%{resets}", bar.label, bar.used_percent.round())
    });
    let bars = bars.collect::<Vec<_>>().join("; ");
    format!(
        "{} {}: {}{}{}{} (read {})",
        limit.provider,
        json!(limit.account),
        word(&limit.status),
        if limit.gateway { " via gateway" } else { "" },
        after(", ", Some(&bars), ""),
        after(" [", limit.error.as_ref(), "]"),
        when(limit.checked_at),
    )
}

fn machine(it: &Machine) -> String {
    let (name, version) = (json!(it.name), after(", ", it.version.as_ref(), ""));
    if it.kind == Kind::Device {
        let is_here = it.current == Some(true);
        let seen = if is_here { "connected now".into() } else { format!("last seen {}", when(it.last_seen_at)) };
        return format!("device {name}: {seen}{version}");
    }
    let stands = match (it.own, it.reached) {
        (true, _) => "this machine, online",
        (false, Some(true)) => "answered since this core started",
        (false, _) => "has not answered since this core started",
    };
    format!("machine {name}: {stands}{}{version}", after(", ", it.os.as_ref(), ""))
}

fn update_lines(Updates { version, channel, server, desktop, agents }: &Updates) -> Vec<String> {
    let app = |name: &str, update: &Option<AppUpdate>| {
        update.as_ref().map(|AppUpdate { phase, version, error }| {
            format!("{name}: {}{}{}", word(phase), after(" ", version.as_ref(), ""), after(" [", error.as_ref(), "]"))
        })
    };
    let mut lines = vec![format!("version: {version} ({channel})")];
    lines.extend(app("server update", server));
    lines.extend(app("desktop update", desktop));
    if agents.is_empty() {
        lines.push("agents: none installed".into());
    }
    lines.extend(agents.iter().map(
        |AgentStands { provider, route, installed, available, offered, state, error, .. }| {
            let offer = if *offered { after(" -> ", available.as_ref(), " available") } else { String::new() };
            let installed = installed.as_deref().unwrap_or("unknown");
            format!(
                "{provider}: {installed}{offer}, {} ({}){}",
                word(state),
                word(route),
                after(" [", error.as_ref(), "]")
            )
        },
    ));
    lines
}

fn event(row: &InboxRow) -> String {
    format!(
        "{}{} {}: {}, {}{} ({})",
        if row.nested { "  under the row above: " } else { "" },
        row.thread_id,
        if row.section == Section::Needs { "needs you" } else { "update" },
        word(&row.kind),
        json!(row.title),
        after(" in ", row.project.as_ref(), ""),
        when(Some(row.at)),
    )
}

fn task(task: &Task) -> String {
    format!(
        "{} {}: {} processes, {}, {}% CPU ({})",
        task.thread_id,
        json!(task.title),
        task.processes,
        memory(task.memory_bytes),
        task.cpu_percent.round(),
        word(&task.status),
    )
}

fn route_lines(Way { gateway, providers }: &Way) -> Vec<String> {
    let way = gateway.as_ref().map_or_else(
        || "route: no subscription gateway; every agent reaches its provider directly".into(),
        |it| {
            let state = if it.enabled { "in use" } else { "configured, off" };
            format!("route: {} {state} ({}, {})", it.name, word(&it.mode), it.origin)
        },
    );
    let served: Vec<_> = providers.iter().filter(|it| it.via_gateway).map(|it| &*it.id).collect();
    vec![way, format!("through it: {}", if served.is_empty() { "none".into() } else { served.join(", ") })]
}

fn summary_lines(summary: &Summary) -> Vec<String> {
    let Summary { version, route, machines, updates, inbox, limits, tasks } = summary;
    let way = route.gateway.as_ref().map(|name| format!("{name} for {} providers", route.providers));
    let highest = limits
        .highest
        .as_ref()
        .map(|top| format!("{} {} {} {}%", top.provider, json!(top.account), top.label, top.used_percent.round()));
    vec![
        format!("version: {} ({}, {})", version.version, version.channel, version.platform),
        format!("route: {}", way.unwrap_or_else(|| "direct, no gateway".into())),
        format!(
            "machines: this machine online, {}/{} other machines answered since this core started, {} paired devices",
            machines.online - 1,
            machines.total - 1,
            machines.devices,
        ),
        format!("updates: {} failing, {} available", updates.failing, updates.available),
        format!("inbox on this machine: {} need the user, {} updates", inbox.needs, inbox.updates),
        format!("limits: {} accounts{}", limits.accounts, after(", highest ", highest.as_ref(), "")),
        format!("tasks: {} processes, {}", tasks.processes, memory(tasks.memory_bytes)),
    ]
}
