//! What the user sees in the app, for the agent that is asked about it. Nobody else is asked: each part is what its page
//! read last.

use super::activity;
use crate::{
    App, devices,
    error::{Error, Result},
    gateway, group, limits, providers, resources,
    router::Ctx,
    settings::settings,
    store::View,
    update,
};
use api::{
    accounts::Quota,
    agent::{
        AgentUpdate, AppUpdate, Bar, Carried, DOMAINS, Gateway, Highest, InboxCount, Limit, LimitCount, Machine,
        MachineCount, MachineKind, Reading, Route, RouteCount, StateParams, Summary, Task, TaskCount, UpdateCount,
        Updates, Version,
    },
    installs::{self, UpdateState},
    settings::{ProxyKind, ProxyMode, SubscriptionProxy},
    update::{Mode, Phase},
};
use serde::Serialize;
use serde_json::json;
use std::{cmp::Reverse, env::consts};

pub async fn state(Ctx { app, .. }: Ctx, StateParams { domain, .. }: StateParams) -> Result<Reading> {
    Ok(match &*domain {
        "summary" => Reading::Summary { summary: summary(app).await?.into() },
        "limits" => Reading::Limits { limits: app.read(limits)? },
        "machines" => Reading::Machines { machines: app.read(machines)? },
        "updates" => Reading::Updates { updates: app.read(updates)? },
        "inbox" => Reading::Inbox { inbox: app.read(activity::inbox)? },
        "tasks" => Reading::Tasks { tasks: tasks(app).await? },
        "version" => Reading::Version { version: version(app) },
        "route" => Reading::Route { route: app.read(route)? },
        _ => return Err(Error::Invalid(format!("domain must be one of {DOMAINS}; got {domain}"))),
    })
}

fn version(app: &App) -> Version {
    let status = update::status(app);
    let own = matches!(status.mode, Mode::Systemd | Mode::Android).then_some(status.channel);
    Version {
        version: update::VERSION.clone(),
        channel: app.channel.clone(),
        track: app.update.of_app().map(|status| status.channel).or(own).map(word),
        platform: consts::OS.into(),
        arch: consts::ARCH.into(),
        build: "executable".into(),
        bun: None,
    }
}

/// How a name of ours is written for a client.
fn word(name: impl Serialize) -> String {
    json!(name).as_str().unwrap_or_default().into()
}

fn limits(view: &View) -> Result<Vec<Limit>> {
    let limit = |quota: Quota| Limit {
        provider: quota.provider_name,
        account: veiled(&quota.label),
        status: quota.status,
        windows: (quota.limits.windows.into_iter())
            .map(|window| Bar { label: window.label, used_percent: window.used_percent, resets_at: window.resets_at })
            .collect(),
        gateway: quota.gateway.is_some(),
        checked_at: quota.checked_at,
        error: quota.error.as_deref().map(veiled),
    };
    Ok(limits::all(view, view.app)?.into_iter().map(limit).collect())
}

/// Of an email in a text, its first letter and its domain are left.
fn veiled(text: &str) -> String {
    let (mut shown, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once('@') {
        let kept = before.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c));
        let domain =
            after.split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-').next().unwrap_or_default();
        let is_domain = domain.match_indices('.').any(|(at, _)| {
            at > 0 && domain[at + 1..].chars().take_while(char::is_ascii_alphabetic).take(2).count() == 2
        });
        match before[kept.len()..].chars().next() {
            Some(first) if is_domain => shown.extend([kept, &first.to_string(), "\u{2026}@"]),
            _ => shown.extend([before, "@"]),
        }
        rest = after;
    }
    shown + rest
}

fn machines(view: &View) -> Result<Vec<Machine>> {
    let app = view.app;
    let machine = |name: String, is_self, os, reached| Machine {
        kind: MachineKind::Machine,
        name,
        is_self,
        os,
        reached,
        last_seen_at: None,
        current: None,
        version: is_self.then(|| update::VERSION.clone()),
    };
    let mut machines: Vec<_> = match group::roster(view)? {
        None => vec![machine("this machine".into(), true, Some(consts::OS.into()), None)],
        Some(roster) => (roster.members())
            .map(|member| {
                let is_self = member.card.core_id == app.keys.id;
                let reached = (!is_self).then(|| group::answered(app, &member.card.core_id));
                machine(member.card.name.clone(), is_self, member.card.os.clone(), reached)
            })
            .collect(),
    };
    let devices = devices::list(view)?;
    let hub = app.hub.lock();
    machines.extend(devices.into_iter().map(|device| Machine {
        kind: MachineKind::Device,
        name: device.client.name,
        is_self: false,
        os: None,
        reached: None,
        last_seen_at: Some(device.last_seen_at),
        current: Some(hub.is_here(device.id)),
        version: Some(device.client.version).filter(|version| !version.is_empty()),
    }));
    Ok(machines)
}

fn updates(view: &View) -> Result<Updates> {
    let app = view.app;
    let agent = |update: installs::AgentUpdate| AgentUpdate {
        offered: is_offered(&update),
        provider: update.provider_id,
        name: update.name,
        route: update.route,
        installed: update.current,
        available: update.latest,
        state: update.state,
        error: update.message.filter(|_| update.state == UpdateState::Failed),
        checked_at: update.checked_at,
    };
    let server = Some(update::status(app)).filter(|status| status.phase != Phase::Idle);
    Ok(Updates {
        version: update::VERSION.clone(),
        channel: app.channel.clone(),
        server: server.map(|it| AppUpdate { phase: word(it.phase), version: it.version, error: it.error }),
        desktop: app.update.of_app().map(|it| AppUpdate {
            phase: word(it.phase),
            version: it.version,
            error: it.error,
        }),
        agents: providers::updates::rows(view, app)?.into_iter().map(agent).collect(),
    })
}

/// Whether the app proposes the release: the one of an update that failed too, unless the user skipped it.
fn is_offered(update: &installs::AgentUpdate) -> bool {
    let is_skipped = update.skipped.is_some() && update.skipped == update.latest;
    let is_newer = update.latest.is_some() && update.current.is_some() && update.latest != update.current;
    !is_skipped && (update.pending || update.state == UpdateState::Failed && is_newer)
}

/// The heaviest first.
async fn tasks(app: &'static App) -> Result<Vec<Task>> {
    let rows = resources::list(app).await?.into_iter().map(|row| Task {
        thread_id: row.thread_id,
        title: row.title,
        status: row.status,
        processes: row.load.processes,
        cpu_percent: row.load.cpu_percent.into(),
        memory_bytes: row.load.memory_bytes,
    });
    let mut tasks: Vec<_> = rows.collect();
    tasks.sort_by_key(|task| Reverse(task.memory_bytes));
    Ok(tasks)
}

fn route(view: &View) -> Result<Route> {
    let providers = view.app.providers.all().into_iter().map(|provider| {
        let via_gateway = gateway::of(view, &provider)?.is_some();
        Ok(Carried { id: provider.id.clone(), name: provider.name.clone(), via_gateway })
    });
    Ok(Route {
        providers: providers.collect::<Result<_>>()?,
        gateway: settings(view)?.subscription_proxy.map(|proxy| Gateway {
            name: match proxy.kind {
                ProxyKind::Douane => "Douane",
                ProxyKind::CliProxyApi => "CLIProxyAPI",
            }
            .into(),
            enabled: proxy.enabled,
            mode: word(proxy.mode.unwrap_or(ProxyMode::Remote)),
            origin: origin(&proxy),
        }),
    })
}

/// Its address without the page, and without what opens it.
fn origin(proxy: &SubscriptionProxy) -> String {
    let url = &proxy.base_url.0;
    let Some((scheme, rest)) = url.split_once("://") else { return url.clone() };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    format!("{scheme}://{host}").to_lowercase()
}

async fn summary(app: &'static App) -> Result<Summary> {
    let tasks = tasks(app).await?;
    let (limits, machines, updates, inbox, route) =
        app.read(|view| Ok((limits(view)?, machines(view)?, updates(view)?, activity::inbox(view)?, route(view)?)))?;
    let bars = limits.iter().flat_map(|limit| limit.windows.iter().map(move |bar| (limit, bar)));
    // The first of those that are as high.
    let highest = bars.reduce(|best, next| if next.1.used_percent > best.1.used_percent { next } else { best });
    let (members, devices): (Vec<_>, Vec<_>) = machines.iter().partition(|it| it.kind == MachineKind::Machine);
    let events = |section: &str| inbox.iter().filter(|row| !row.nested && row.section == section).count();
    let apps = |phases: &[&str]| {
        [&updates.server, &updates.desktop].into_iter().flatten().filter(|app| phases.contains(&&*app.phase)).count()
    };
    let agents = |is: fn(&&AgentUpdate) -> bool| updates.agents.iter().filter(is).count();
    Ok(Summary {
        version: version(app),
        route: RouteCount {
            gateway: route.gateway.filter(|gateway| gateway.enabled).map(|gateway| gateway.name),
            providers: route.providers.iter().filter(|provider| provider.via_gateway).count(),
        },
        machines: MachineCount {
            online: members.iter().filter(|it| it.is_self || it.reached == Some(true)).count(),
            total: members.len(),
            devices: devices.len(),
        },
        updates: UpdateCount {
            failing: agents(|agent| agent.state == UpdateState::Failed) + apps(&["error"]),
            // A release that the desktop app has, and that waits for it to start again, is `ready`.
            available: agents(|agent| agent.offered) + apps(&["available", "ready"]),
        },
        inbox: InboxCount { needs: events("needs"), updates: events("updates") },
        limits: LimitCount {
            accounts: limits.len(),
            highest: highest.map(|(limit, bar)| Highest {
                provider: limit.provider.clone(),
                account: limit.account.clone(),
                label: bar.label.clone(),
                used_percent: bar.used_percent,
            }),
        },
        tasks: TaskCount {
            processes: tasks.iter().map(|task| task.processes).sum(),
            memory_bytes: tasks.iter().map(|task| task.memory_bytes).sum(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::veiled;

    #[test]
    fn an_email_is_never_whole() {
        for (text, shown) in [
            ("Work (ada.lovelace@example.com)", "Work (a\u{2026}@example.com)"),
            ("Personal", "Personal"),
            ("a@b, c.d@example.org.", "a@b, c\u{2026}@example.org."),
        ] {
            assert_eq!(veiled(text), shown);
        }
    }
}
