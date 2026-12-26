//! Whether the firewall of the system lets a phone on the same network in, and having it do so.

use crate::{App, error::Result, router::Routes};
use api::devices::{
    Firewall, FirewallAllow, FirewallState as State, FirewallStatus, FirewallTrouble as Trouble,
    Network::{self, Domain, Private, Public},
};
use parking_lot::Mutex;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use std::{collections::BTreeSet, env, time::Duration};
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
/// nothing is known. Each change of the network has a number.
#[derive(Default)]
pub struct Gate(Mutex<(u64, BTreeSet<String>)>);

impl Gate {
    /// The network changed, and with it which of its parts are private.
    pub fn close(&self) {
        let (network, open) = &mut *self.0.lock();
        *network += 1;
        open.clear();
    }

    pub fn lets(&self, adapter: &str) -> bool {
        self.0.lock().1.contains(adapter)
    }
}

/// What the system says of its firewall.
#[derive(Deserialize)]
struct Seen {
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
    let network = app.reach.gate.0.lock().0;
    let (found, open) = read().await?;
    let mut gate = app.reach.gate.0.lock();
    if gate.0 == network && gate.1 != open {
        gate.1 = open;
        app.reach.asked.notify_one();
    }
    Ok(found)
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

fn judge(seen: &Seen) -> (Firewall, BTreeSet<String>) {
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
