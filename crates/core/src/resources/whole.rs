//! An agent with the MCP servers that run for it. Each of them is a child of the host by itself, and what they use is
//! what their conversation uses.

use crate::{App, turns::Run};
use host::{ChildId, Measure, Traffic};
use std::collections::HashMap;

/// The servers that run for these agents, and which agent each is for.
pub fn servers(app: &App, runs: &[Run]) -> HashMap<ChildId, ChildId> {
    let agent = |thread| Some(runs.iter().find(|run| run.thread == thread)?.child);
    app.mcp.servers.lock().iter().filter_map(|(server, thread)| Some((*server, agent(*thread)?))).collect()
}

/// Measures every child, with the processes of these agents and of their servers. Each comes with the agent it is for,
/// which is itself for all but a server.
pub async fn parts(app: &App, runs: &[Run], inside: Vec<ChildId>) -> Vec<(ChildId, Measure)> {
    let servers = servers(app, runs);
    let theirs = servers.iter().filter(|(_, agent)| inside.contains(agent)).map(|(server, _)| *server);
    let measures = app.host.measure(inside.iter().copied().chain(theirs).collect()).await;
    known(&servers, measures)
}

/// Measures the agents, each with its servers.
pub async fn measure(app: &App, runs: &[Run], inside: Vec<ChildId>) -> Vec<Measure> {
    whole(parts(app, runs, inside).await)
}

/// The same with what they read and write, see [`host::Host::watch`].
pub async fn watch(app: &App, runs: &[Run]) -> Vec<Measure> {
    let servers = servers(app, runs);
    whole(known(&servers, app.host.watch().await))
}

fn known(servers: &HashMap<ChildId, ChildId>, measures: Vec<Measure>) -> Vec<(ChildId, Measure)> {
    let agent = |child| servers.get(&child).copied().unwrap_or(child);
    measures.into_iter().map(|measure| (agent(measure.child), measure)).collect()
}

fn whole(parts: Vec<(ChildId, Measure)>) -> Vec<Measure> {
    let (agents, servers): (Vec<_>, Vec<_>) = parts.into_iter().partition(|(agent, part)| *agent == part.child);
    let mut agents: Vec<_> = agents.into_iter().map(|(_, agent)| agent).collect();
    for (of, server) in servers {
        let Some(agent) = agents.iter_mut().find(|agent| agent.child == of) else { continue };
        let (load, more) = (&mut agent.load, server.load);
        load.processes += more.processes;
        load.cpu_percent += more.cpu_percent;
        load.memory += more.memory;
        load.resident = both(load.resident, more.resident, |one, other| one + other);
        // An agent with nothing inside is one nobody asked about, or one that is gone.
        if !agent.inside.is_empty() {
            agent.inside.extend(server.inside);
        }
        agent.disk = both(agent.disk, server.disk, moved);
        agent.network = both(agent.network, server.network, moved);
    }
    agents
}

fn both<T>(one: Option<T>, other: Option<T>, sum: impl Fn(T, T) -> T) -> Option<T> {
    match (one, other) {
        (Some(one), Some(other)) => Some(sum(one, other)),
        (one, other) => one.or(other),
    }
}

fn moved(one: Traffic, other: Traffic) -> Traffic {
    let pace = both(one.pace, other.pace, |[read, wrote], [reads, writes]| [read + reads, wrote + writes]);
    Traffic { since: one.since.min(other.since), read: one.read + other.read, wrote: one.wrote + other.wrote, pace }
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::{Load, Process};

    #[test]
    fn what_a_server_uses_is_what_its_agent_uses() {
        let child = |child, memory, pace| Measure {
            child,
            load: Load { processes: 1, cpu_percent: 2.0, memory, resident: None },
            inside: vec![Process { pid: child as u32, ..Process::default() }],
            disk: Some(Traffic { since: 100 - child, read: memory, wrote: 1, pace }),
            ..Measure::default()
        };
        let servers = [(2, 1), (4, 9)].into();
        let measures = vec![child(1, 10, Some([1.0, 2.0])), child(2, 20, None), child(3, 40, None), child(4, 80, None)];
        let [one, other] = &*whole(known(&servers, measures)) else { panic!("a server of nobody is nothing") };
        assert_eq!((one.child, one.load.processes, one.load.memory, one.load.cpu_percent), (1, 2, 30, 4.0));
        assert_eq!(one.inside.iter().map(|it| it.pid).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(one.disk, Some(Traffic { since: 98, read: 30, wrote: 2, pace: Some([1.0, 2.0]) }));
        assert_eq!((other.child, other.load.memory), (3, 40));
    }
}
