//! The MCP servers of the old Boite, the ways of outside agents to its mochis, and what wakes those. All of them come
//! in turned off, with what opens them: that Boite may still use it, and a token that one of them renews is worth
//! nothing to the other.

use super::{Old, is_new};
use crate::{
    error::Result,
    mcp::{
        self,
        safe::{Grant, Key, Own},
    },
    mochis::remote,
    token,
};
use api::{
    MochiId,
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
const TRIGGERS: &str =
    "SELECT data FROM agent_entities WHERE kind = 'trigger' AND data ->> 'agentId' = ?1 ORDER BY rowid";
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
        let mut given = self.secrets::<Given>("mcp-secrets.json")?;
        let mut grants = self.secrets::<Grant>("mcp-oauth.json")?;
        self.app.write(|tx| {
            for server in servers {
                if is_new(tx, format!("mcp:{}", server.id))? && tx.find::<Server>(server.id.clone())?.is_none() {
                    let Given { env, headers } = given.remove(&server.id).unwrap_or_default();
                    let own = Own { env, headers, grant: grants.remove(&server.id) };
                    mcp::take_over(tx, server, own)?;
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

    pub(super) fn mailboxes(&self, mochi: MochiId) -> Result<Vec<Mailbox>> {
        self.beside(format!("a mailbox of {mochi}"), MAILBOXES, [mochi])
    }

    /// Each with what opens it, if it is a webhook.
    pub(super) fn triggers(&self, mochi: MochiId) -> Result<Vec<(Trigger, Option<String>)>> {
        let mut opens = self.secrets::<String>("mochi-trigger-secrets.json")?;
        let found = self.beside::<Trigger>(format!("a trigger of {mochi}"), TRIGGERS, [mochi])?.into_iter();
        Ok(found.map(|trigger| (opens.remove(trigger.id.as_str()), trigger)).map(|(key, it)| (it, key)).collect())
    }
}
