//! Which process of a conversation is ended.

use super::{Excess, floor};
use api::{Time, trace::Limit};
use host::{ChildId, Measure, Process};

/// How long, in milliseconds, an agent takes at most to be all there.
const BIRTH: u64 = 3000;

/// Whether a process is the agent, or what a launcher of it started before it said its first word: its real program, and
/// its own helpers.
fn is_agent(agent: &Measure, spoke: Option<Time>, process: &Process) -> bool {
    // The clock of the system may not be that of the host.
    let since = agent.inside.iter().find(|it| it.pid == agent.pid).map_or(agent.since, |first| first.since);
    // And it may have gone back since: then nobody knows how long this took.
    let birth = spoke.map(|at| at.0.cast_unsigned().saturating_sub(agent.since)).filter(|birth| *birth > 0);
    process.pid == agent.pid || process.since < since + birth.map_or(BIRTH, |birth| birth.min(BIRTH))
}

/// The heaviest process that an agent, which `spoke` first then, or one of its servers started, or such a server, unless
/// all of them together are not what fills the machine. It comes with the child it is in.
pub fn victim(parts: &[(ChildId, Measure)], spoke: Option<Time>, excess: Excess) -> Option<(ChildId, &Process)> {
    let started = parts.iter().filter(|(agent, _)| *agent == excess.child).flat_map(|(agent, part)| {
        let may_end = move |it: &&Process| it.ended.is_none() && (part.child != *agent || !is_agent(part, spoke, it));
        part.inside.iter().filter(may_end).map(move |process| (part.child, process))
    });
    let worth = excess.limit != Limit::Machine
        || started.clone().map(|(_, process)| process.memory).sum::<u64>() >= floor(excess.bytes);
    started.max_by_key(|(_, process)| process.memory).filter(|_| worth)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn an_agent_is_never_what_is_ended() {
        let process = |pid, since, mb| Process { pid, since, memory: mb * MB, ..Process::default() };
        let part = |child, pid, inside| Measure { child, pid, since: 50_000, inside, ..Measure::default() };
        let agent = |inside| [(1, part(1, 10, inside))];
        let over = |limit| Excess { child: 1, limit, bytes: 800 * MB };
        let spoke = Some(Time(51_000));
        let ended = |parts: &[_], limit| victim(parts, spoke, over(limit)).map(|(child, it)| (child, it.pid));
        // Its launcher, then the real one, then a build and what that started.
        let busy = agent(vec![
            process(10, 50_000, 900),
            process(11, 50_400, 800),
            process(12, 60_000, 40),
            process(13, 61_000, 300),
        ]);
        assert_eq!(ended(&busy, Limit::ThreadQuota), Some((1, 13)));
        assert_eq!(ended(&busy, Limit::Machine), Some((1, 13)));
        let idle = agent(vec![process(10, 50_000, 900), process(12, 60_000, 40)]);
        assert_eq!(ended(&idle, Limit::Budget), Some((1, 12)));
        assert_eq!(ended(&idle, Limit::Machine), None, "ending it would give nothing back");
        assert_eq!(ended(&agent(vec![process(10, 50_000, 900)]), Limit::Budget), None);
        // A server that runs for it is not the agent, however early it started. That of another one is not touched.
        let [idle] = idle;
        let served =
            [idle, (1, part(2, 20, vec![process(20, 50_100, 500)])), (3, part(4, 30, vec![process(30, 0, 999)]))];
        assert_eq!(ended(&served, Limit::ThreadQuota), Some((2, 20)));
        // Once it speaks, what it starts is its work. One that is slow to, that spoke to a core before, or that spoke
        // after the clock went back, is all there after a while. The clock of the system is late here.
        let early = agent(vec![process(10, 49_500, 900), process(11, 49_900, 800), process(12, 50_600, 300)]);
        let ended =
            |spoke: Option<i64>| victim(&early, spoke.map(Time), over(Limit::ThreadQuota)).map(|(_, it)| it.pid);
        assert_eq!(ended(Some(51_000)), Some(12));
        assert_eq!([Some(52_000), Some(90_000), None, Some(49_000)].map(ended), [None; 4]);
    }
}
