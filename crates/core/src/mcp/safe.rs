//! What opens the servers, in a file of its own: a copy of the journal opens nothing. No answer, event or log has any
//! of it, and what repeats a value is [masked](crate::secrets::mask) from the moment the value is here.

use super::oauth::{Client, Tokens};
use crate::{
    App,
    disk::write_private,
    error::{Result, log},
    secrets::mask::Known,
};
use api::{
    RemoteId, TriggerId,
    mcp::{Patch, Server, Values, Way},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};

const FILE: &str = "mcp.json";

#[derive(Default)]
pub struct Safe(Mutex<Held>);

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Held {
    /// By the id of the server.
    pub servers: BTreeMap<String, Own>,
    /// What opens the [way](crate::mochis::remote) of an outside agent to a mochi.
    pub remotes: BTreeMap<RemoteId, Key>,
    /// What opens a [webhook](crate::mochis::triggers::webhook).
    pub triggers: BTreeMap<TriggerId, String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Key {
    /// The hash of its token.
    pub token: String,
    /// The line that a notice to it carries.
    pub header: Option<String>,
}

/// What one server is given.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub env: Values,
    pub headers: Values,
    pub grant: Option<Grant>,
}

/// What came of a sign-in, and the clients it was done with, by who signs people in.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Grant {
    /// The address of the server when it was given: it is good for no other.
    pub url: String,
    pub resource: String,
    pub issuer: String,
    pub token_endpoint: String,
    pub revocation_endpoint: Option<String>,
    pub clients: BTreeMap<String, Client>,
    pub tokens: Option<Tokens>,
    /// The tokens were not renewed: the person has to sign in again.
    pub lost: bool,
    /// What the server missed since the last sign-in.
    pub wanted_scope: Option<String>,
}

impl Grant {
    /// Whether it opens the server as it is now.
    pub fn is_good(&self, server: &Server) -> bool {
        self.tokens.is_some() && matches!(&server.way, Way::Http { url, oauth: Some(_) } if *url == self.url)
    }
}

impl Safe {
    /// Reads the file. One that makes no sense is put aside, and the person gives the keys again.
    pub fn open(&self, dir: &Path, known: &Known) -> Result<()> {
        let path = dir.join(FILE);
        let text = match fs::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            text => text?,
        };
        match serde_json::from_slice::<Held>(&text) {
            Ok(held) => {
                held.learn(known);
                *self.0.lock() = held;
            }
            Err(_) => {
                fs::rename(&path, path.with_extension("broken"))?;
                log!("{} made no sense: the MCP servers have lost their keys", path.display());
            }
        }
        Ok(())
    }

    pub fn of(&self, server: &str) -> Own {
        self.0.lock().servers.get(server).cloned().unwrap_or_default()
    }

    pub fn remote(&self, id: RemoteId) -> Key {
        self.0.lock().remotes.get(&id).cloned().unwrap_or_default()
    }

    pub fn trigger(&self, id: TriggerId) -> Option<String> {
        self.0.lock().triggers.get(&id).cloned()
    }

    /// Changes what is kept, on the disk first.
    pub fn change<T>(app: &App, change: impl FnOnce(&mut Held) -> T) -> Result<T> {
        let mut now = app.mcp.safe.0.lock();
        let mut held = now.clone();
        let made = change(&mut held);
        held.learn(&app.secrets.known);
        write_private(&app.dir.join(FILE), &serde_json::to_vec(&held)?)?;
        *now = held;
        Ok(made)
    }

    /// Forgets the keys of what is not there. A core that ends between this file and its journal leaves such a key.
    pub fn sweep(app: &App, has: impl Fn(&str) -> bool) -> Result<()> {
        let is_clean = |held: &Held| {
            held.servers.keys().all(|id| has(id))
                && held.remotes.keys().all(|id| has(id.as_str()))
                && held.triggers.keys().all(|id| has(id.as_str()))
        };
        if is_clean(&app.mcp.safe.0.lock()) {
            return Ok(());
        }
        Self::change(app, |held| {
            held.servers.retain(|id, _| has(id));
            held.remotes.retain(|id, _| has(id.as_str()));
            held.triggers.retain(|id, _| has(id.as_str()));
        })
    }
}

impl Held {
    fn learn(&self, known: &Known) {
        for (id, secret) in &self.triggers {
            known.learn(&format!("{id} secret"), secret);
        }
        for (id, key) in &self.remotes {
            if let Some((_, value)) = key.header.as_deref().and_then(|line| line.split_once(": ")) {
                known.learn(&format!("{id} header"), value);
            }
        }
        for (id, own) in &self.servers {
            for (name, value) in own.env.iter().chain(&own.headers) {
                known.learn(&format!("{id} {name}"), value);
                // A server repeats a token without the word in front of it.
                if let Some((_, bare)) = value.split_once(' ') {
                    known.learn(&format!("{id} {name}"), bare);
                }
            }
            let Some(grant) = &own.grant else { continue };
            let tokens =
                grant.tokens.iter().flat_map(|tokens| [Some(&tokens.access_token), tokens.refresh_token.as_ref()]);
            let secrets = grant.clients.values().map(|client| client.client_secret.as_ref());
            tokens.chain(secrets).flatten().for_each(|secret| known.learn(&format!("{id} sign-in"), secret));
        }
    }
}

/// Puts some values in and takes others away. Those of names that are not `kept` go.
pub fn patch(values: &mut Values, patch: Patch, kept: &[String]) {
    values.retain(|name, _| kept.contains(name));
    values.extend(patch.into_iter().filter_map(|(name, value)| Some((name, value?))));
}
