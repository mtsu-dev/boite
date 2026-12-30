//! Whether the firewall of the system lets a phone on the same network in, and having it do so.

use crate::{App, error::Result, router::Routes};
use api::devices::{
    Firewall, FirewallAllow, FirewallState as State, FirewallStatus, FirewallTrouble as Trouble,
    Network::{self, Domain, Private, Public},
};
use parking_lot::Mutex;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    env, mem,
    time::{Duration, Instant},
};
use tokio::process::Command;

const LOOK: Duration = Duration::from_secs(15);
/// The system asks for rights, and a person may be slow.
const CHANGE: Duration = Duration::from_secs(5 * 60);
/// What the system calls a private network, in a set of them.
const PRIVATE: u32 = 2;
const BLOCKS: u32 = 0;
const ALLOWS: u32 = 1;

pub fn routes(routes: &mut Routes) {
    routes.call::<FirewallStatus, _>(|ctx, _| status(ctx.app));
    routes.call::<FirewallAllow, _>(|ctx, _| allow(ctx.app));
}

/// The adapters that others may come in by without the system asking the person: what was last read, and none while
/// nothing is known.
#[derive(Default)]
pub struct Gate(Mutex<Seen>);

#[derive(Default)]
struct Seen {
    /// Each change of the network has a number.
    network: u64,
    open: BTreeSet<String>,
    /// The system was asked about the network as it is now, even if it said nothing.
    is_asked: bool,
    /// It said nothing the last time.
    has_failed: bool,
    /// Since when the network is another one than the system spoke of.
    unsure: Option<Instant>,
}

impl Gate {
    /// The network changed, and with it which of its parts are private: all but these adapters, which are where they
    /// were. One that never stops changing leaves no time to ask, and none is known then.
    pub fn close(&self, but: &BTreeSet<String>) {
        let mut seen = self.0.lock();
        let is_late = seen.unsure.get_or_insert_with(Instant::now).elapsed() > LOOK;
        seen.network += 1;
        (seen.is_asked, seen.has_failed) = (false, false);
        seen.open.retain(|adapter| !is_late && but.contains(adapter));
    }

    /// Takes what the system says of that network, or that it said nothing. The first time it may only be slow, as it is
    /// when it starts: it is to be asked again, and nothing changes until then. Gives whether the doors are to be looked
    /// at.
    fn hear(&self, network: u64, open: Option<&BTreeSet<String>>) -> bool {
        let mut seen = self.0.lock();
        if seen.network != network {
            return false;
        }
        let is_silent = open.is_none();
        if is_silent && !mem::replace(&mut seen.has_failed, true) {
            return mem::take(&mut seen.is_asked);
        }
        (seen.has_failed, seen.unsure) = (is_silent, None);
        let open = open.cloned().unwrap_or_default();
        let is_news = !seen.is_asked || seen.open != open;
        (seen.is_asked, seen.open) = (true, open);
        is_news
    }

    pub fn lets(&self, adapter: &str) -> bool {
        self.0.lock().open.contains(adapter)
    }

    /// Whether the doors are where this network has them, and not only where nothing is known of it.
    pub fn is_asked(&self) -> bool {
        !host::Firewall::IS_THERE || self.0.lock().is_asked
    }
}

/// What the system says of its firewall.
#[derive(Deserialize)]
struct Said {
    rules: Value,
    networks: Value,
    /// The kinds of network it is off for.
    off: u32,
}

#[derive(Deserialize)]
struct Rule {
    action: u32,
    profiles: u32,
}

#[derive(Deserialize)]
struct Adapter {
    adapter: String,
    category: String,
}

pub async fn status(app: &App) -> Result<Firewall> {
    let network = app.reach.gate.0.lock().network;
    let read = read().await;
    let said = read.as_ref().ok().filter(|(found, _)| found.state != State::Error);
    if app.reach.gate.hear(network, said.map(|(_, open)| open)) {
        app.reach.asked.notify_one();
    }
    read.map(|(found, _)| found)
}

/// What it comes to, and the adapters that it lets others in by.
async fn read() -> Result<(Firewall, BTreeSet<String>)> {
    let nothing = |state, detail| {
        (Firewall { state, networks: vec![], allowed: vec![], blocked: vec![], detail }, BTreeSet::new())
    };
    let Some(system) = host::Firewall::of(&env::current_exe()?) else { return Ok(nothing(State::Unsupported, None)) };
    Ok(match run(system.look, LOOK).await? {
        (None, _) => nothing(State::Error, Some(Trouble::Timeout)),
        (Some(0), said) => match serde_json::from_slice(&said) {
            Ok(seen) => judge(&seen),
            Err(_) => nothing(State::Error, Some(Trouble::Unknown)),
        },
        _ => nothing(State::Error, Some(Trouble::Unknown)),
    })
}

/// Nobody is asked for what is there already, or for what could not be read.
async fn allow(app: &App) -> Result<Firewall> {
    let before = status(app).await?;
    let system = host::Firewall::of(&env::current_exe()?);
    let (Some(system), State::Unset | State::Blocked) = (system, before.state) else { return Ok(before) };
    let (code, _) = run(system.allow, CHANGE).await?;
    let after = status(app).await?;
    if matches!(after.state, State::Ready | State::Error) {
        return Ok(after);
    }
    let detail = match code {
        None => Trouble::Timeout,
        Some(host::Firewall::REFUSED) => Trouble::Cancelled,
        Some(_) => Trouble::Unknown,
    };
    Ok(Firewall { detail: Some(detail), ..after })
}

/// How a command of the system ended, if it did, and what it printed.
async fn run(command: Command, limit: Duration) -> Result<(Option<i32>, Vec<u8>)> {
    let ran = host::capture(command, &[], limit, 1 << 20, || {}).await?;
    Ok((ran.status.map(|status| status.code().unwrap_or(-1)), ran.stdout))
}

fn judge(seen: &Said) -> (Firewall, BTreeSet<String>) {
    let kind = |adapter: &Adapter| match adapter.category.to_lowercase() {
        _ if adapter.adapter.to_lowercase().starts_with("tailscale") => None,
        name if name == "public" => Some(Public),
        name if name == "private" => Some(Private),
        name if name.starts_with("domain") => Some(Domain),
        _ => None,
    };
    let adapters = list::<Adapter>(&seen.networks);
    let here: Vec<_> = adapters.iter().filter_map(kind).collect();
    let networks: Vec<_> = [Public, Private, Domain].into_iter().filter(|kind| here.contains(kind)).collect();
    let has =
        |action| list::<Rule>(&seen.rules).iter().any(|rule| rule.action == action && rule.profiles & PRIVATE != 0);
    let state = match () {
        () if networks.is_empty() => State::Ready,
        () if !networks.contains(&Private) => State::Public,
        () if seen.off & PRIVATE != 0 => State::Ready,
        // It wins over a rule that allows.
        () if has(BLOCKS) => State::Blocked,
        () if has(ALLOWS) => State::Ready,
        () => State::Unset,
    };
    let when = |is_it: bool| -> Vec<Network> { is_it.then_some(Private).into_iter().collect() };
    let (allowed, blocked) = (when(state == State::Ready && !networks.is_empty()), when(state == State::Blocked));
    let private = adapters.iter().filter(|adapter| !allowed.is_empty() && kind(adapter) == Some(Private));
    let open = private.map(|adapter| adapter.adapter.clone()).collect();
    (Firewall { state, networks, allowed, blocked, detail: None }, open)
}

/// The system writes a list of one as the one.
fn list<T: DeserializeOwned>(value: &Value) -> Vec<T> {
    let all = value.as_array().map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    all.iter().filter_map(|one| api::from_value(one).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_door_is_shut_by_an_answer_and_not_by_a_slow_one() {
        let gate = Gate::default();
        let named = |names: &[&str]| -> BTreeSet<String> { names.iter().map(ToString::to_string).collect() };
        let (home, both) = (named(&["Wi-Fi"]), named(&["Wi-Fi", "Ethernet"]));
        let is = || {
            let seen = gate.0.lock();
            (seen.is_asked, Vec::from_iter(seen.open.clone()))
        };
        assert!(gate.hear(0, Some(&both)) && !gate.hear(0, Some(&both)));
        // The cable is on another network, and what was said of the one before counts no more.
        gate.close(&home);
        assert!(!gate.hear(0, Some(&both)));
        assert_eq!(is(), (false, vec!["Wi-Fi".into()]));
        // Whoever looks at the doors asks again as long as it was not asked.
        assert!(!gate.hear(1, None));
        assert_eq!(is(), (false, vec!["Wi-Fi".into()]));
        assert!(gate.hear(1, None));
        assert_eq!(is(), (true, vec![]));
        assert!(!gate.hear(1, None), "it still says nothing");
        assert!(gate.hear(1, Some(&home)) && gate.hear(1, None), "the first one is asked again");
        assert_eq!(is(), (false, vec!["Wi-Fi".into()]));
        // It changes again and again, and nobody could say whether that door may be open.
        gate.close(&home);
        assert_eq!(is(), (false, vec!["Wi-Fi".into()]));
        gate.0.lock().unsure = Instant::now().checked_sub(2 * LOOK);
        gate.close(&home);
        assert_eq!(is(), (false, vec![]));
    }

    #[test]
    fn what_the_system_says_is_judged() {
        let judged = |rules: Value, networks: &[(&str, &str)], off: u32| {
            let networks: Vec<_> = networks
                .iter()
                .map(|(adapter, category)| json!({ "adapter": adapter, "category": category }))
                .collect();
            let (seen, open) =
                judge(&serde_json::from_value(json!({ "rules": rules, "networks": networks, "off": off })).unwrap());
            assert_eq!(!open.is_empty(), !seen.allowed.is_empty());
            assert!(!open.contains("Tailscale"));
            (seen.state, seen.networks, seen.allowed, seen.blocked)
        };
        let (allows, blocks) = (json!({ "action": 1, "profiles": 2 }), json!({ "action": 0, "profiles": 6 }));
        let home = [("Wi-Fi", "Private"), ("Tailscale", "Public")];
        assert_eq!(judged(json!([]), &home, 0), (State::Unset, vec![Private], vec![], vec![]));
        assert_eq!(judged(allows.clone(), &home, 0), (State::Ready, vec![Private], vec![Private], vec![]));
        assert_eq!(judged(json!([allows, blocks]), &home, 0), (State::Blocked, vec![Private], vec![], vec![Private]));
        assert_eq!(judged(json!([blocks]), &home, PRIVATE), (State::Ready, vec![Private], vec![Private], vec![]));
        let cafe = [("Wi-Fi", "Public"), ("Ethernet", "DomainAuthenticated")];
        assert_eq!(judged(json!([]), &cafe, 0), (State::Public, vec![Public, Domain], vec![], vec![]));
        assert_eq!(judged(json!([]), &home[1..], 0), (State::Ready, vec![], vec![], vec![]));
    }
}
