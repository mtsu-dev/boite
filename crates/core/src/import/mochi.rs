//! A mochi, which comes in with its conversation. Its folder stays where it is.

use super::Old;
use crate::{error::Result, mochis::Former};
use api::{
    MochiSessionId,
    mochis::{Grant, Profile, Session},
};
use std::path::PathBuf;

const ENTITY: &str = "SELECT data FROM agent_entities WHERE kind = ?1 AND id = ?2";
const ROUTINES: &str =
    "SELECT data FROM agent_entities WHERE kind = 'routine' AND data ->> 'agentId' = ?1 ORDER BY rowid";

impl Old {
    /// The one whose session this is.
    pub(super) fn mochi(&self, id: MochiSessionId) -> Result<Option<Former>> {
        let Some(session) = self.needed::<Session>(ENTITY, ("session", id))? else { return Ok(None) };
        let id = session.agent_id;
        let Some(profile) = self.needed::<Profile>(ENTITY, ("profile", id))? else { return Ok(None) };
        let brain = match self.setting::<Option<PathBuf>>("agents:brain-root")? {
            None => self.folder.join("agent-workspaces").join(id.to_string()).join("brain"),
            Some(root) => root.join(self.kept::<PathBuf>("agents:brain-dir", id)?),
        };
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
        }))
    }
}
