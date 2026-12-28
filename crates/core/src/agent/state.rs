//! What the user sees in the app, for an agent that is asked about it. Each part is read where its page reads it, and
//! nobody is asked anything for it.

use crate::{
    asks, error::Result, gateway, group, limits, order, projects, providers::updates, resources, router::Ctx,
    settings::settings, store::View, update,
};
use api::{
    ThreadId,
    agent::{
        AgentStands, AppUpdate, Domain, Gateway, Highest, InboxRow, InboxSum, Kind, Limit, LimitSum, Machine,
        MachineSum, News, Reading, RouteSum, Section, Served, StateParams, Summary, Task, TaskSum, UpdateSum, Updates,
        Version, Way, Window,
    },
    installs::UpdateState,
    pulls::PullRequestWatch,
    settings::ProxyMode,
    threads::{Thread, ThreadStatus},
    update::{Mode, Phase},
};
use hyper::Uri;
use std::{cmp::Reverse, collections::HashMap, env::consts};

pub async fn read(Ctx { app, .. }: Ctx, StateParams { domain, .. }: StateParams) -> Result<Reading> {
    let tasks = match domain {
        Domain::Tasks | Domain::Summary => tasks(resources::list(app).await?),
        _ => vec![],
    };
    app.read(|view| {
        Ok(match domain {
            Domain::Summary => Reading::Summary { summary: summary(view, &tasks)? },
            Domain::Limits => Reading::Limits { limits: limits(view)? },
            Domain::Machines => Reading::Machines { machines: machines(view)? },
            Domain::Updates => Reading::Updates { updates: updates(view)? },
            Domain::Inbox => Reading::Inbox { inbox: inbox(view)? },
            Domain::Tasks => Reading::Tasks { tasks },
            Domain::Version => Reading::Version { version: version(view)? },
            Domain::Route => Reading::Route { route: route(view)? },
        })
    })
}

fn version(view: &View) -> Result<Version> {
    let own = update::status(view.app);
    Ok(Version {
        version: own.current_version,
        channel: view.app.channel.clone(),
        track: (own.mode == Mode::Systemd).then_some(own.channel),
        platform: consts::OS.into(),
        arch: update::PROCESSOR.into(),
        build: "executable".into(),
        bun: None,
    })
}

/// An address of mail with its first letter and its domain.
fn veiled(text: &str) -> String {
    let is_name = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let mut said = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('@') {
        let name = before.len() - before.chars().rev().take_while(|c| is_name(*c)).count();
        let domain = after.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')).next().unwrap_or("");
        match before[name..].chars().next().filter(|_| domain.contains('.')) {
            Some(first) => said.extend([&before[..name], first.encode_utf8(&mut [0; 4]), "\u{2026}@"]),
            None => said.extend([before, "@"]),
        }
        rest = after;
    }
    said + rest
}

fn limits(view: &View) -> Result<Vec<Limit>> {
    let row = |quota: api::accounts::Quota| Limit {
        provider: quota.provider_name,
        account: veiled(&quota.label),
        status: quota.status,
        windows: quota
            .limits
            .windows
            .into_iter()
            .map(|window| Window {
                label: window.label,
                used_percent: window.used_percent,
                resets_at: window.resets_at,
            })
            .collect(),
        gateway: quota.gateway.is_some(),
        checked_at: quota.checked_at,
        error: quota.error.as_deref().map(veiled),
    };
    Ok(limits::all(view, view.app)?.into_iter().map(row).collect())
}

/// Those of the group, or this one alone, then the devices.
fn machines(view: &View) -> Result<Vec<Machine>> {
    let version = Some(update::VERSION.clone());
    let own = |name: String| Machine {
        kind: Kind::Machine,
        name,
        own: true,
        os: Some(consts::OS.into()),
        reached: None,
        last_seen_at: None,
        current: None,
        version: version.clone(),
    };
    let mut machines: Vec<_> = match group::roster(view)? {
        None => vec![own("this machine".into())],
        Some(roster) => roster
            .members()
            .map(|member| match &member.card {
                card if card.core_id == view.app.keys.id => Machine { os: card.os.clone(), ..own(card.name.clone()) },
                card => Machine {
                    own: false,
                    os: card.os.clone(),
                    reached: Some(group::has_answered(view.app, &card.core_id)),
                    version: None,
                    ..own(card.name.clone())
                },
            })
            .collect(),
    };
    let hub = view.app.hub.lock();
    machines.extend(crate::devices::list(view)?.into_iter().map(|device| Machine {
        kind: Kind::Device,
        own: false,
        os: None,
        last_seen_at: Some(device.last_seen_at),
        current: Some(hub.is_here(device.id)),
        version: Some(device.client.version).filter(|version| !version.is_empty()),
        ..own(device.client.name)
    }));
    Ok(machines)
}

fn updates(view: &View) -> Result<Updates> {
    let own = update::status(view.app);
    let row = |agent: api::installs::AgentUpdate| AgentStands {
        offered: agent.pending,
        provider: agent.provider_id,
        name: agent.name,
        route: agent.route,
        installed: agent.current,
        available: agent.latest,
        state: agent.state,
        error: agent.message.filter(|_| agent.state == UpdateState::Failed),
        checked_at: agent.checked_at,
    };
    let server = AppUpdate { phase: own.phase, version: own.version, error: own.error };
    Ok(Updates {
        version: own.current_version,
        channel: view.app.channel.clone(),
        server: Some(server).filter(|server| server.phase != Phase::Idle),
        desktop: None,
        agents: updates::rows(view, view.app)?.into_iter().map(row).collect(),
    })
}

/// The rows of the page Activity: what the user decides, a failure until they read it, and what an agent put in Done
/// before they did. A turn that ended is not news by itself.
fn inbox(view: &View) -> Result<Vec<InboxRow>> {
    let mut asked = HashMap::new();
    for ask in asks::permissions(view, None)? {
        asked.entry(ask.thread_id).or_insert((News::Permission, ask.created_at));
    }
    for ask in asks::questions(view, None)? {
        let first = asked.get(&ask.thread_id).filter(|(kind, _)| *kind == News::Question).map(|(_, at)| *at);
        asked.insert(ask.thread_id, (News::Question, first.unwrap_or(ask.created_at)));
    }
    let shown: HashMap<ThreadId, Thread> = view
        .rows::<Thread>("WHERE NOT archived", [])?
        .into_iter()
        .filter(|thread| !thread.is_private() && thread.council_id.is_none() && thread.snoozed_until.is_none())
        .map(|thread| (thread.id, thread))
        .collect();
    // What it still watches or runs has more for it to say.
    let rests = |thread: &Thread| match thread.status {
        ThreadStatus::Error => true,
        ThreadStatus::Idle => {
            thread.background_work.is_none() && !thread.pull_request_watches.iter().any(PullRequestWatch::waits)
        }
        ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting => false,
    };
    let news = |thread: &Thread| match asked.get(&thread.id) {
        Some((kind, _)) => Some(*kind),
        // A mochi says how it stands with its picture.
        None if thread.agent_session_id.is_some() || !thread.unread => None,
        None if thread.status == ThreadStatus::Error => Some(News::Failed),
        None => {
            thread.agent_done_at.filter(|_| thread.status == ThreadStatus::Idle && rests(thread)).map(|_| News::Done)
        }
    };
    // The kind of a row, the conversation that leads it, and those below it.
    let mut rows = HashMap::<(ThreadId, News), Vec<&Thread>>::new();
    for thread in shown.values() {
        let Some(kind) = news(thread) else { continue };
        let parent = thread.parent_thread_id.map(|parent| shown.get(&parent));
        let is_seen_to = match parent {
            // The work of a parent that is put away or gone went with it, and one at work deals with it.
            Some(parent) => kind == News::Failed && !parent.is_some_and(rests),
            None => false,
        };
        if is_seen_to {
            continue;
        }
        // A parent has its child below it when both wait for the same, or when it has nothing of its own to say.
        let lead = parent.flatten().filter(|parent| news(parent).is_none_or(|own| own == kind)).unwrap_or(thread);
        rows.entry((lead.id, kind)).or_default().push(thread);
    }
    let mut rows: Vec<_> = rows.into_iter().collect();
    order::by_key(&mut rows, |((lead, kind), _)| {
        (*kind.max(&News::Permission), Reverse(shown[lead].updated_at), *lead)
    });
    let mut inbox = vec![];
    for ((lead, kind), mut below) in rows {
        below.retain(|thread| thread.id != lead);
        order::by_key(&mut below, |thread| (Reverse(thread.updated_at), thread.id));
        for (nth, thread) in [&shown[&lead]].into_iter().chain(below).enumerate() {
            inbox.push(InboxRow {
                thread_id: thread.id,
                title: thread.title.clone(),
                project: projects::of(view, thread)?.map(|project| project.name),
                kind,
                section: if kind == News::Done { Section::Updates } else { Section::Needs },
                nested: nth > 0,
                at: asked.get(&thread.id).map_or(thread.updated_at, |(_, at)| *at),
            });
        }
    }
    Ok(inbox)
}

/// The conversations with something running, the heaviest first.
fn tasks(all: Vec<api::resources::ThreadResources>) -> Vec<Task> {
    let mut tasks: Vec<_> = all
        .into_iter()
        .map(|row| Task {
            thread_id: row.thread_id,
            title: row.title,
            status: row.status,
            processes: row.load.processes,
            cpu_percent: row.load.cpu_percent,
            memory_bytes: row.load.memory_bytes,
        })
        .collect();
    order::by_key(&mut tasks, |task| Reverse(task.memory_bytes));
    tasks
}

/// Where an address leads, without whatever comes after the host.
fn origin(address: &str) -> String {
    let Ok(address) = address.parse::<Uri>() else { return String::new() };
    let port = address.port().map(|port| format!(":{port}")).unwrap_or_default();
    format!("{}://{}{port}", address.scheme_str().unwrap_or("http"), address.host().unwrap_or_default())
}

fn route(view: &View) -> Result<Way> {
    let proxy = settings(view)?.subscription_proxy;
    let mut providers = vec![];
    for provider in view.app.providers.all() {
        let via_gateway = gateway::of(view, &provider)?.is_some();
        providers.push(Served { id: provider.id.clone(), name: provider.name.clone(), via_gateway });
    }
    let gateway = proxy.map(|proxy| Gateway {
        name: gateway::name(proxy.kind).into(),
        enabled: proxy.enabled,
        mode: proxy.mode.unwrap_or(ProxyMode::Remote),
        origin: origin(&proxy.base_url.0),
    });
    Ok(Way { gateway, providers })
}

fn summary(view: &View, tasks: &[Task]) -> Result<Summary> {
    let (limits, machines, updates, inbox, route) =
        (limits(view)?, machines(view)?, updates(view)?, inbox(view)?, route(view)?);
    let windows = limits.iter().flat_map(|limit| limit.windows.iter().map(move |window| (limit, window)));
    let highest = windows.reduce(|most, next| if next.1.used_percent > most.1.used_percent { next } else { most });
    let members = machines.iter().filter(|machine| machine.kind == Kind::Machine);
    let (total, online) =
        (members.clone().count(), members.filter(|machine| machine.own || machine.reached == Some(true)).count());
    let app = |phase| usize::from(updates.server.as_ref().is_some_and(|server| server.phase == phase));
    let of = |section| inbox.iter().filter(|row| !row.nested && row.section == section).count();
    Ok(Summary {
        version: version(view)?,
        route: RouteSum {
            gateway: route.gateway.filter(|gateway| gateway.enabled).map(|gateway| gateway.name),
            providers: route.providers.iter().filter(|provider| provider.via_gateway).count(),
        },
        machines: MachineSum { online, total, devices: machines.len() - total },
        updates: UpdateSum {
            failing: updates.agents.iter().filter(|agent| agent.state == UpdateState::Failed).count()
                + app(Phase::Error),
            available: updates.agents.iter().filter(|agent| agent.offered).count() + app(Phase::Available),
        },
        inbox: InboxSum { needs: of(Section::Needs), updates: of(Section::Updates) },
        limits: LimitSum {
            accounts: limits.len(),
            highest: highest.map(|(limit, window)| Highest {
                provider: limit.provider.clone(),
                account: limit.account.clone(),
                label: window.label.clone(),
                used_percent: window.used_percent,
            }),
        },
        tasks: TaskSum {
            processes: tasks.iter().map(|task| task.processes).sum(),
            memory_bytes: tasks.iter().map(|task| task.memory_bytes).sum(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::veiled;

    #[test]
    fn an_address_of_mail_is_not_whole() {
        let cases = [
            ("ann.lee@example.com", "a\u{2026}@example.com"),
            ("Work (bo@mail.example.org), bo@home", "Work (b\u{2026}@mail.example.org), bo@home"),
            ("no address", "no address"),
            ("@example.com", "@example.com"),
        ];
        for (text, said) in cases {
            assert_eq!(veiled(text), said);
        }
    }
}
