//! The MCP servers of the old Boite, the ways of outside agents to its mochis, and what wakes those, with what opens them.
//! All of them come in turned off while that Boite may still use it: a token that one of them renews is worth nothing to
//! the other.

use super::{Old, marks::is_new};
use crate::{
    error::Result,
    mcp::{
        self,
        safe::{Grant, Key, Own},
    },
    mochis::{
        mail::{self, Queued, Reading, Seen, Sort},
        remote, triggers,
    },
    token,
};
use api::{
    MochiId, Time, TriggerId,
    mails::Mailbox,
    mcp::{Server, Values},
    remote::Access,
    triggers::Trigger,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use std::{collections::BTreeMap, fs, io::ErrorKind};

const SERVERS: &str = "
    SELECT one.value FROM settings, json_each(settings.value) AS one WHERE settings.key = 'mcp:servers' ORDER BY one.id";
const REMOTES: &str =
    "SELECT data FROM agent_entities WHERE kind = 'remote' AND data ->> 'agentId' = ?1 ORDER BY rowid";
/// Each with when it last began a turn, which a test does not count for, and when a webhook last came.
const TRIGGERS: &str = "
    SELECT json_array(json(data),
      iif(data ->> 'lastFiredAt' = tested.value ->> 'testAt', tested.value ->> 'realAt', data ->> 'lastFiredAt'),
      tried.value ->> '$')
    FROM agent_entities LEFT JOIN settings AS tested ON tested.key = 'agents:trigger-test-at:' || id
      LEFT JOIN settings AS tried ON tried.key = 'agents:trigger-webhook-at:' || id
    WHERE kind = 'trigger' AND data ->> 'agentId' = ?1 ORDER BY agent_entities.rowid";
const MAILBOXES: &str =
    "SELECT data FROM agent_entities WHERE kind = 'mailbox' AND data ->> 'agentId' = ?1 ORDER BY rowid";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Given {
    env: Values,
    headers: Values,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Opens {
    token: String,
    notify_header: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Log {
    seq: u64,
}

/// How far a mailbox was read. A sort that was cut there is over: when in doubt, the mail wakes its mochi.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Read {
    since: Option<Time>,
    checked_at: Option<Time>,
    full_at: Option<Time>,
    idle_since: Option<Time>,
    seen: BTreeMap<String, Time>,
    queues: BTreeMap<TriggerId, Vec<String>>,
    /// The mails that a model read or was reading, by their trigger.
    sorted: BTreeMap<TriggerId, BTreeMap<String, String>>,
}

impl Old {
    /// What a file beside the journal says of each thing, by its id.
    fn secrets<T: DeserializeOwned>(&self, file: &str) -> Result<BTreeMap<String, T>> {
        let text = match fs::read(self.folder.join(file)) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
            text => text?,
        };
        let all = serde_json::from_slice::<BTreeMap<String, Value>>(&text).unwrap_or_else(|_| {
            crate::error::log!("import: {file} makes no sense and stays there");
            BTreeMap::new()
        });
        Ok(all.into_iter().filter_map(|(id, one)| Some((id, serde_json::from_value(one).ok()?))).collect())
    }

    pub(super) fn servers(&self) -> Result<()> {
        let servers = self.beside::<Server>("an MCP server", SERVERS, [])?;
        // It writes the next ones beside those, and says in the journal which of the two counts.
        let next = "mcp-secrets.pending.json";
        let is_next = self.setting::<bool>("mcp:secrets-pending")? && self.folder.join(next).exists();
        let mut given = self.secrets::<Given>(if is_next { next } else { "mcp-secrets.json" })?;
        let mut grants = self.secrets::<Grant>("mcp-oauth.json")?;
        self.app.write(|tx| {
            for server in servers {
                if is_new(tx, format!("mcp:{}", server.id))? && tx.find::<Server>(server.id.clone())?.is_none() {
                    let Given { env, headers } = given.remove(&server.id).unwrap_or_default();
                    let own = Own { env, headers, grant: grants.remove(&server.id) };
                    mcp::take_over(tx, server, own, self.goes_on())?;
                }
            }
            Ok(())
        })
    }

    pub(super) fn remotes(&self, mochi: MochiId) -> Result<Vec<remote::Former>> {
        let mut opens = self.secrets::<Opens>("mochi-remote-secrets.json")?;
        let bring = |access: Access| {
            let Log { seq } = self.kept("agents:remote-log", access.id)?;
            let key = opens.remove(access.id.as_str());
            let key =
                key.map(|Opens { token, notify_header }| Key { token: token::hash(token), header: notify_header });
            Ok(remote::Former { access, key, seq })
        };
        self.beside::<Access>(format!("a remote access of {mochi}"), REMOTES, [mochi])?.into_iter().map(bring).collect()
    }

    pub(super) fn mailboxes(&self, mochi: MochiId) -> Result<Vec<mail::Former>> {
        let bring = |mailbox: Mailbox| {
            let read: Read = self.kept("agents:mail-state", mailbox.id)?;
            let Read { since, checked_at, full_at, idle_since, seen, queues, sorted } = read;
            let queue = |(trigger, mails): (TriggerId, Vec<String>)| {
                let is_sorted = |id: &String| sorted.get(&trigger).is_some_and(|marks| marks.contains_key(id));
                let queued = |id| Queued { sort: if is_sorted(&id) { Sort::Wakes } else { Sort::New }, id };
                (trigger, mails.into_iter().map(queued).collect())
            };
            let queues = queues.into_iter().map(queue).collect();
            let reading = Reading { since, checked_at, full_at, idle_since, queues, ..Reading::default() };
            Ok(mail::Former { mailbox, reading, seen: Seen(seen) })
        };
        let found = self.beside::<Mailbox>(format!("a mailbox of {mochi}"), MAILBOXES, [mochi])?;
        found.into_iter().map(bring).collect()
    }

    /// Each with what opens it, if it is a webhook.
    pub(super) fn triggers(&self, mochi: MochiId) -> Result<Vec<triggers::Former>> {
        let mut opens = self.secrets::<String>("mochi-trigger-secrets.json")?;
        let found = self.beside::<(Trigger, _, _)>(format!("a trigger of {mochi}"), TRIGGERS, [mochi])?.into_iter();
        let found = found.map(|(trigger, fired_at, tried_at)| {
            let secret = opens.remove(trigger.id.as_str());
            triggers::Former { trigger, fired_at, tried_at, secret }
        });
        Ok(found.collect())
    }
}
