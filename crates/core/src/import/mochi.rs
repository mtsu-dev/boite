//! A mochi, which comes in with its conversation. Its folder stays where it is.

use super::Old;
use crate::{
    error::Result,
    mochis::{Fact, Former},
};
use api::{
    MochiSessionId, ThreadId,
    mochis::{Grant, Profile, Session},
};
use serde::Deserialize;
use std::path::PathBuf;

const ENTITY: &str = "SELECT data FROM agent_entities WHERE kind = ?1 AND id = ?2";
const ROUTINES: &str =
    "SELECT data FROM agent_entities WHERE kind = 'routine' AND data ->> 'agentId' = ?1 ORDER BY rowid";

/// What the pass of a routine had taken from what waits, and never told.
const TAKEN: &str = "
    SELECT one.value FROM settings, json_each(settings.value -> 'facts') AS one
    WHERE settings.key GLOB 'agents:apart-run:*' AND settings.value ->> 'agentId' = ?1";

/// What waits for a mochi there: what happened, and the turns that something else asked for.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Pending {
    facts: Vec<Held>,
    events: Vec<Turn>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Held {
    key: String,
    text: String,
    /// One on another machine comes after that machine and its project.
    #[serde(default)]
    thread_ids: Vec<String>,
    /// Without it, it waits for the next turn.
    #[serde(default)]
    urgent: bool,
    #[serde(default)]
    quiet: bool,
    #[serde(default)]
    needs: bool,
}

#[derive(Deserialize)]
struct Turn {
    key: String,
    prompt: String,
}

impl Pending {
    fn all(self) -> Vec<Fact> {
        let facts = self.facts.into_iter().map(|Held { key, text, thread_ids, urgent, quiet, needs }| {
            let thread = thread_ids.first().and_then(|id| id.rsplit('/').next()?.parse::<ThreadId>().ok());
            Fact { key, text, thread, waits: quiet || !urgent, needs, ..Fact::default() }
        });
        let turns = self.events.into_iter().map(|Turn { key, prompt: text }| Fact { key, text, ..Fact::default() });
        facts.chain(turns).collect()
    }
}

impl Old {
    /// The folder that a person chose for theirs. That Boite looked for links below it only, and here nothing on the way
    /// to one of them may be a link.
    pub(super) fn brains(&self) -> Result<Option<PathBuf>> {
        let chosen = self.setting::<Option<PathBuf>>("agents:brain-root")?;
        Ok(chosen.map(|root| host::real(&root).unwrap_or(root)))
    }

    /// The one whose session this is.
    pub(super) fn mochi(&self, id: MochiSessionId) -> Result<Option<Former>> {
        let Some(session) = self.needed::<Session>(ENTITY, ("session", id))? else { return Ok(None) };
        let id = session.agent_id;
        let Some(profile) = self.needed::<Profile>(ENTITY, ("profile", id))? else { return Ok(None) };
        let brain = match self.brains()? {
            None => self.folder.join("agent-workspaces").join(id.to_string()).join("brain"),
            Some(root) => root.join(self.kept::<PathBuf>("agents:brain-dir", id)?),
        };
        let habits = self.habits(&profile, session.thread_id, &brain)?;
        let mut waits = self.kept::<Pending>("agents:pending", id)?;
        if self.goes_on() {
            waits.facts.extend(self.beside::<Held>(format!("what a pass of {id} was told"), TAKEN, [id])?);
        }
        Ok(Some(Former {
            profile,
            session,
            config: self.kept("agents:runtime", id)?,
            routines: self.beside(format!("a routine of {id}"), ROUTINES, [id])?,
            brain,
            grants: self.setting::<Vec<Grant>>("agents:account-grants")?,
            remotes: self.remotes(id)?,
            triggers: self.triggers(id)?,
            mailboxes: self.mailboxes(id)?,
            facts: waits.all(),
            habits,
        }))
    }
}
