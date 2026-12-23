//! What this core says of itself.

use super::Server;
use crate::{App, Caller, update, words};
use api::{
    PROTOCOL, Time,
    core::{CoreInfo, Endpoint, Principal, Welcome},
    devices::Role,
};
use serde_json::{Map, json};
use std::{env, fs, path::Path, process};

pub fn info(app: &App, dir: &Path, endpoint: Endpoint) -> CoreInfo {
    let (mode, reason, note) = host::FOLLOWS;
    let now = Time::now();
    CoreInfo {
        version: update::VERSION.clone(),
        protocol_version: PROTOCOL,
        features: features(),
        core_id: app.keys.id.clone(),
        hostname: machine_name(),
        os: env::consts::OS.into(),
        channel: app.channel.clone(),
        pid: process::id(),
        started_at: now,
        now,
        endpoint,
        data_dir: dir.to_string_lossy().into(),
        trace: json!({ "os": env::consts::OS, "mode": mode, "reason": reason, "note": note }),
    }
}

/// What the answers of this core have that those of an older one did not.
fn features() -> Map<String, serde_json::Value> {
    [
        "threadSnapshots",
        "readingPages",
        "messagePositions",
        "deferredToolParts",
        "deferredThinking",
        "loadEvents",
        "listChanges",
        "threadListPages",
        "attachmentUploads",
        "browserStream",
        "catalogDrops",
        "chunkedUploads",
        "chunkedAnswers",
        "composerPersistence",
        "composerPages",
        "deviceKeys",
        "settingsHome",
        "botsHome",
        "botMove",
        "botMoveQueue",
        "botMoveBrain",
        "threadMachineMove",
        "messageSearch",
        "deviceProjects",
        "deviceAgentSettings",
        "boiteInstructions",
        "pluginGrants",
        "gatewayMove",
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
    let name = env::var("COMPUTERNAME").ok().or_else(|| fs::read_to_string("/etc/hostname").ok());
    name.map_or_else(|| "this machine".into(), |name| name.trim().into())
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
        Welcome { core, principal, thread_id, session: None, device: None }
    }
}
