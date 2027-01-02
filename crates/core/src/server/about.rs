//! What this core says of itself.

use super::{Body, Server, reply, who::elsewhere};
use crate::{App, Caller, builds, update, words};
use api::{
    PROTOCOL, Time,
    core::{CoreInfo, Endpoint, Principal, Welcome},
    devices::Role,
};
use hyper::{Response, StatusCode, header::HeaderMap};
use serde_json::{Map, json};
use std::{env, net::IpAddr, path::Path, process};

pub fn info(app: &App, dir: &Path, endpoint: Endpoint) -> CoreInfo {
    let (mode, reason, note) = host::FOLLOWS;
    let now = Time::now();
    CoreInfo {
        version: update::VERSION.clone(),
        protocol_version: PROTOCOL,
        features: features(),
        core_id: app.keys.id.clone(),
        hostname: machine_name(),
        os: host::OS.into(),
        channel: app.channel.clone(),
        pid: process::id(),
        started_at: now,
        now,
        endpoint,
        data_dir: dir.to_string_lossy().into(),
        trace: json!({ "os": host::OS, "mode": mode, "reason": reason, "note": note }),
    }
}

/// Whether it is there, and for whoever asks from this machine, which one it is.
pub fn health(headers: &HeaderMap, from: IpAddr) -> Response<Body> {
    let near = json!({ "ok": true, "version": *update::VERSION, "pid": process::id(), "bundleHash": null });
    reply(StatusCode::OK, &if elsewhere(headers, from).is_none() { near } else { json!({ "ok": true }) })
}

/// What the answers of this core have that those of an older one did not.
fn features() -> Map<String, serde_json::Value> {
    [
        "threadSnapshots",
        "threadPrefixProofs",
        "readingPages",
        "messagePositions",
        "deferredToolParts",
        "deferredThinking",
        "diffOnlyToolParts",
        "streamChannels",
        "loadEvents",
        "listChanges",
        "threadListPages",
        "archivedThreads",
        "resumeAfterAbsence",
        "attachmentUploads",
        "sharedUploads",
        "browserStream",
        "catalogDrops",
        "chunkedUploads",
        "chunkedAnswers",
        "chunkedRequests",
        "composerPersistence",
        "composerPages",
        "deviceKeys",
        "settingsHome",
        "botsHome",
        "botMove",
        "botMoveQueue",
        "botMoveBrain",
        "botMerge",
        "botDomains",
        "threadMachineMove",
        "revealMachines",
        "messageSearch",
        "messageFind",
        "deviceProjects",
        "deviceAgentSettings",
        "boiteInstructions",
        "pluginGrants",
        "gatewayMove",
        "desktopUpdates",
        "draftPreparation",
    ]
    .into_iter()
    .map(|name| (name.to_string(), true.into()))
    .collect()
}

/// What the apps and the other machines call this one: as its owner named it, else as its host is called.
pub fn machine_name() -> String {
    let given = env::var("BOITE_MACHINE_NAME").unwrap_or_default();
    match given.trim() {
        "" => hostname(),
        given => words::start(given, 100),
    }
}

/// What the network calls this machine.
pub fn hostname() -> String {
    Some(host::hostname()).filter(|name| !name.is_empty()).unwrap_or_else(|| "this machine".into())
}

impl Server {
    pub fn welcome(&self, caller: Caller) -> Welcome {
        let (principal, thread_id) = match caller {
            Caller::Core | Caller::Owner | Caller::Paired(_, Role::Owner) => (Principal::Owner, None),
            Caller::Paired(_, Role::Device) => (Principal::Session, None),
            Caller::Agent(thread) => (Principal::Agent, Some(thread)),
            Caller::Plugin(_) => (Principal::Plugin, None),
        };
        let mut core = CoreInfo { now: Time::now(), ..self.info.clone() };
        if let Some(address) = self.app.reach.address() {
            core.endpoint.host = address.to_string();
        }
        // It can come while the core runs.
        if builds::has_fleet() {
            core.features.insert("fleet".into(), true.into());
        }
        Welcome { core, principal, thread_id, session: None, device: None, link: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, fs};

    /// What the TypeScript core never learned to do.
    const ONLY_HERE: [&str; 4] = ["chunkedRequests", "messageFind", "resumeAfterAbsence", "sharedUploads"];

    /// The clients show a part of the interface only to a core that says it has it, so nothing fails without the word.
    #[test]
    fn what_it_can_do_is_what_the_typescript_core_says() {
        let theirs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/core/src/core.ts");
        let theirs = fs::read_to_string(theirs).unwrap();
        let line = theirs.lines().find_map(|line| line.trim().strip_prefix("features: { ")).unwrap();
        let theirs = line.split(", ").filter_map(|one| Some(one.split_once(": true")?.0));
        let expected: BTreeSet<_> = theirs.chain(ONLY_HERE).collect();
        let ours = features();
        assert_eq!(ours.keys().map(String::as_str).collect::<BTreeSet<_>>(), expected);
    }
}
