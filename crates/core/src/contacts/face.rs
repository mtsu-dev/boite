//! What a contact sees of whoever it is linked to: a machine, or a whole group as one.

use crate::{App, error::Result, group, store::Db, words};
use serde::{Deserialize, Serialize};

/// What one side gives the other of itself.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub core_id: String,
    pub public_key: String,
    #[serde(rename = "box")]
    pub sealed: String,
    pub machine: String,
}

pub fn card(db: &Db, app: &App) -> Result<Card> {
    let keys = &app.keys;
    let (core_id, public_key, sealed) = (keys.id.clone(), keys.public.clone(), keys.sealed_public.clone());
    Ok(Card { core_id, public_key, sealed, machine: own_face(db)? })
}

/// What a contact calls the owner of this machine.
pub fn own_face(db: &Db) -> Result<String> {
    Ok(face(db)?.unwrap_or_else(group::own_name))
}

/// The name of the group, once a machine of it speaks for all of them: a contact sees one Boite then.
pub fn face(db: &Db) -> Result<Option<String>> {
    let roster = group::roster(db)?.filter(|roster| roster.bots_home.is_some());
    Ok(roster.map(|roster| words::start(roster.name.trim(), 100)).filter(|name| !name.is_empty()))
}
