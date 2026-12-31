//! Looking for what is newer on every machine: by itself when a person comes back after a while, and when they ask.

use super::{asks, known, that_answer};
use crate::{
    app::{Machines, Order},
    ask::Ask,
    desk::update::{self as own, Step, is_old},
    facts::Fact,
    pages::policy,
    store::{News, Store},
};
use api::{
    Method, Refresh, Time,
    installs::{self, AgentUpdate, UpdateState},
    policy::Rule,
    update::{self, Phase, Status},
};

/// Whether a machine looks now. What a core said before it went away says nothing of that.
pub fn is_on(store: &Store) -> bool {
    let (boite, agents) = known(store);
    let is_there = boite.is_some_and(|boite| boite.phase == Phase::Checking)
        || agents.iter().any(|agent| agent.state == UpdateState::Checking);
    store.update.as_ref().is_some_and(|own| own.phase == own::Phase::Checking) || store.connected && is_there
}

/// Whether a server could not look: it forgets what it offered then.
pub fn failed(boite: &Status) -> bool {
    boite.phase == Phase::Error && boite.version.is_none()
}

pub fn is_unseen(agent: &AgentUpdate) -> bool {
    agent.state == UpdateState::Failed && agent.failed_phase == Some(installs::Phase::Check)
}

/// Whether a person may have a machine look for this.
fn may(store: &Store, rule: Rule) -> bool {
    !store.guest && !policy::forbids(store, rule)
}

/// The last time that all of them looked for all that they may. None while one never did, or could not.
pub fn last(all: Machines) -> Option<Time> {
    that_answer(all).filter_map(|(_, store)| last_of(store)).min().flatten()
}

fn last_of(store: &Store) -> Option<Option<Time>> {
    let (boite, agents) = known(store);
    let own = store.update.as_ref().filter(|_| may(store, Rule::UpdatesApp)).map(|own| own.checked);
    let boite = boite.filter(|_| may(store, Rule::UpdatesServer));
    let boite = boite.map(|boite| boite.checked_at.filter(|_| !failed(boite)));
    let agents = agents.iter().filter(|_| may(store, Rule::UpdatesAgents));
    let agents = agents.map(|agent| agent.checked_at.filter(|_| !is_unseen(agent)));
    own.into_iter().chain(boite).chain(agents).min()
}

/// Has a machine look, for a person who asks. What it said before stays when it may not.
pub fn at<M: Method<Params = Refresh>>() -> Order {
    Order::Ask(ask::<M>(News::Refused))
}

/// Has all of them look, for a person who asks.
pub fn everywhere(all: Machines) -> Vec<Order> {
    that_answer(all).flat_map(|(seat, store)| all_of(store).map(move |one| one.on(seat))).collect()
}

/// Whether a person can have it look for anything.
pub fn can(store: &Store) -> bool {
    all_of(store).next().is_some()
}

fn all_of(store: &Store) -> impl Iterator<Item = Order> + use<> {
    let own = store.update.as_ref().filter(|own| !own.is_busy() && may(store, Rule::UpdatesApp));
    let may = |rule| store.connected && may(store, rule);
    let boite = known(store).0.filter(|_| may(Rule::UpdatesServer)).map(|_| at::<update::Get>());
    let agents = store.facts.known::<installs::Updates>().filter(|_| may(Rule::UpdatesAgents));
    [own.map(|_| asks(Step::Look)), boite, agents.map(|_| at::<installs::Updates>())].into_iter().flatten()
}

/// What has a machine look for a person who is back, when nobody did for a while. What failed to come stays as it says, unless
/// something else there is to be looked for, and so does an offer of Boite, which looks once more before it brings anything.
pub fn again(store: &mut Store) -> Vec<Ask> {
    let is_old = |at: Option<Time>| at.is_none_or(is_old);
    let has_told = store.facts.of::<update::Get>().is_some() && store.facts.of::<installs::Updates>().is_some();
    if store.guest || !has_told || !is_old(store.looked) {
        return Vec::new();
    }
    let (boite, agents) = known(store);
    // The core leaves out those that are at work.
    let rests = |agent: &&AgentUpdate| agent.state == UpdateState::Idle || is_unseen(agent);
    let is_known = |boite: &&Status| matches!(boite.phase, Phase::Idle | Phase::Current | Phase::Blocked);
    let boite = boite.filter(|boite| is_known(boite) || failed(boite)).is_some_and(|boite| is_old(boite.checked_at));
    let boite = boite && !policy::forbids(store, Rule::UpdatesServer);
    let agents = agents.iter().filter(rests).any(|agent| is_old(agent.checked_at));
    let agents = agents && !policy::forbids(store, Rule::UpdatesAgents);
    let asks =
        [boite.then(|| ask::<update::Get>(|_| News::Done)), agents.then(|| ask::<installs::Updates>(|_| News::Done))];
    let asks: Vec<_> = asks.into_iter().flatten().collect();
    if !asks.is_empty() {
        store.looked = Some(Time::now());
    }
    asks
}

/// Has a core look. What it said before stays when it cannot.
fn ask<M: Method<Params = Refresh>>(refused: fn(String) -> News) -> Ask {
    Ask::of::<M>(Refresh { refresh: true }, move |answer| match answer {
        Ok(answer) => News::Learned(Fact::of::<M>(Ok(answer))),
        Err(problem) => refused(problem.message),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A server that was in this phase and an agent in this state, each looked at so many minutes ago.
    fn server((phase, boite): (&str, i64), (state, failed, agent): (&str, Option<&str>, i64)) -> Store {
        let ago = |minutes: i64| Time::now().0 - minutes * 60_000;
        let status = json!({
            "mode": "systemd", "phase": phase, "currentVersion": "2.0.0", "version": null, "channel": "stable",
            "choosesChannel": true, "movedToRelease": null, "pendingMove": null, "publishedAt": null,
            "checkedAt": ago(boite), "received": 0, "total": null, "error": null,
        });
        let agent = json!([{
            "providerId": "claude", "name": "Claude", "route": "self", "current": "1.0.0", "latest": "1.0.0",
            "pending": false, "skipped": null, "state": state, "message": null, "failedPhase": failed,
            "checkedAt": ago(agent),
        }]);
        let mut store = Store::default();
        store.facts.keep(Fact::of::<update::Get>(Ok(serde_json::from_value(status).unwrap())));
        assert!(again(&mut store).is_empty(), "nobody knows yet what its agents are at");
        store.facts.keep(Fact::of::<installs::Updates>(Ok(serde_json::from_value(agent).unwrap())));
        store
    }

    #[test]
    fn a_person_who_is_back_has_a_machine_look_for_what_nobody_did_for_a_while() {
        let (boite, agents) = ("core.updateStatus", "providers.updates");
        let (old, new) = (16, 14);
        for (mut server, asked) in [
            (server(("current", old), ("idle", None, old)), vec![boite, agents]),
            (server(("current", new), ("idle", None, new)), vec![]),
            (server(("blocked", old), ("idle", None, new)), vec![boite]),
            (server(("available", old), ("idle", None, old)), vec![agents]),
            (server(("downloading", old), ("updating", None, old)), vec![]),
            (server(("current", new), ("failed", Some("install"), old)), vec![]),
            // One that could not look says no version, and a clock can be ahead of this one.
            (server(("error", old), ("failed", Some("check"), old)), vec![boite, agents]),
            (server(("current", -90), ("idle", None, new)), vec![boite]),
        ] {
            let names = |asks: Vec<Ask>| asks.iter().map(|ask| format!("{ask:?}")).collect::<Vec<_>>();
            assert_eq!(names(again(&mut server)), asked);
            assert!(again(&mut server).is_empty(), "it was asked a moment ago");
            server.looked = Some(Time(Time::now().0 - old * 60_000));
            assert_eq!(names(again(&mut server)), asked);
        }
    }

    #[test]
    fn one_that_never_looked_does_so_at_once_unless_it_may_not() {
        let mut store = server(("idle", 0), ("idle", None, 0));
        assert!(again(&mut store).is_empty());
        let mut agents = store.facts.known::<installs::Updates>().unwrap().clone();
        agents[0].checked_at = None;
        store.facts.keep(Fact::of::<installs::Updates>(Ok(agents)));
        store.guest = true;
        assert!(again(&mut store).is_empty());
        store.guest = false;
        assert_eq!(again(&mut store).len(), 1);
    }

    #[test]
    fn an_agent_that_is_at_something_keeps_nobody_from_looking_for_the_others() {
        for (state, failed) in [("updating", None), ("failed", Some("install"))] {
            let mut store = server(("current", 0), (state, failed, 60));
            let mut agents = store.facts.known::<installs::Updates>().unwrap().clone();
            assert!(again(&mut store).is_empty(), "{state}");
            agents.push(AgentUpdate { state: UpdateState::Idle, failed_phase: None, ..agents[0].clone() });
            store.facts.keep(Fact::of::<installs::Updates>(Ok(agents)));
            assert_eq!(again(&mut store).len(), 1, "{state}");
        }
    }

    #[test]
    fn a_person_has_a_machine_look_for_all_that_they_may() {
        let mut store = server(("current", 20), ("idle", None, 10));
        store.update = Some(own::State {
            phase: own::Phase::Current,
            current: "2.0.0".into(),
            version: None,
            channel: update::Channel::default(),
            received: 0,
            total: None,
            why: None,
            checked: Some(Time(Time::now().0 - 30 * 60_000)),
            moved: None,
        });
        let asked = |store: &Store| all_of(store).map(|one| format!("{one:?}")).collect::<Vec<_>>().join(" ");
        let since = |store: &Store| last_of(store).map(|last| (Time::now().0 - last.unwrap().0) / 60_000);
        let (app, boite, agents) = ("Desk(Update(Look))", "Ask(core.updateStatus)", "Ask(providers.updates)");
        assert_eq!(asked(&store), app, "its core is away");
        store.connected = true;
        assert_eq!((asked(&store), since(&store)), (format!("{app} {boite} {agents}"), Some(30)));
        store.update.as_mut().unwrap().phase = own::Phase::Downloading;
        assert_eq!(asked(&store), format!("{boite} {agents}"));
        store.update = None;
        for (rules, asks, last) in [
            (json!({ "agents": "off" }), boite, Some(20)),
            (json!({ "server": "off" }), agents, Some(10)),
            (json!({ "server": "off", "agents": "off" }), "", None),
        ] {
            let locked: Vec<_> = rules.as_object().unwrap().keys().map(|rule| format!("updates.{rule}")).collect();
            let policy = json!({
                "file": "/etc/policy.json", "present": true, "values": { "updates": rules }, "locked": locked,
                "problems": [], "failedClosed": false, "readAt": 0,
            });
            store.facts.keep(Fact::of::<api::policy::Get>(Ok(serde_json::from_value(policy).unwrap())));
            assert_eq!((&*asked(&store), since(&store)), (asks, last));
            store.looked = None;
            let by_itself: Vec<_> = again(&mut store).iter().map(|ask| format!("Ask({ask:?})")).collect();
            assert_eq!(by_itself.join(" "), if last == Some(20) { boite } else { "" });
        }
        store.facts.forget::<api::policy::Get>();
        store.guest = true;
        assert_eq!((&*asked(&store), last_of(&store), can(&store)), ("", None, false));
    }

    #[test]
    fn a_core_that_went_away_does_not_look_for_ever() {
        let mut store = server(("checking", 0), ("checking", None, 0));
        assert!(!is_on(&store));
        store.connected = true;
        assert!(is_on(&store));
    }
}
