//! Whom an agent names when it asks for something: a contact of this machine, or, on the home of the mochis, one that
//! any machine of the group is linked to.

use super::{
    Known,
    copies::{self, Through},
    elsewhere, list, machines,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group,
    store::Db,
    team::far::dashed,
};
use api::contacts::{AskParams, Target};

/// A contact by its name, whatever its capitals and spaces, or by its id.
pub fn named(db: &Db, name: &str) -> Result<Option<Known>> {
    Ok(list(db)?.into_iter().find(|known| is_called(&known.core_id, &known.name, name)))
}

fn is_called(id: &str, own: &str, name: &str) -> bool {
    let (name, own) = (name.trim().to_lowercase(), own.to_lowercase());
    id == name || own == name || dashed(&own) == name
}

/// One that can be asked from here.
pub fn find(db: &Db, app: &App, name: &str) -> Result<Option<Known>> {
    if let Some(known) = named(db, name)? {
        return Ok(Some(known));
    }
    if !machines::is_home(db, app)? {
        return Ok(None);
    }
    let mut told = elsewhere::others(db, &[])?.into_iter();
    let told = told.find(|one| is_called(&one.held.core_id, &one.held.name, name));
    told.map(|told| elsewhere::known(db, told)).transpose()
}

/// One that something here is open to, or that is known by name alone, and the machine that is linked to it.
fn linked_elsewhere(db: &Db, name: &str) -> Result<Option<(String, String)>> {
    for Known { shown, through, .. } in copies::everybody(db)? {
        if let Some(Through { machine, .. }) = through.filter(|_| is_called(&shown.core_id, &shown.name, name)) {
            return Ok(Some((shown.name, group::member(db, &machine)?.card.name)));
        }
    }
    Ok(None)
}

pub fn contact(db: &Db, app: &App, name: &str) -> Result<Known> {
    if let Some(known) = find(db, app, name)? {
        return Ok(known);
    }
    if let Some((name, machine)) = linked_elsewhere(db, name)? {
        if machines::is_home(db, app)? {
            refuse!(
                "contact: {name} is linked to {machine}, which has not told this machine about it yet; update Boite on \
                 {machine}, or retry in a minute"
            );
        }
        refuse!(
            "contact: {name} is linked to {machine}, another machine of this group: ask from a thread there. From here a \
             thread writes to those that boite threads list shows of {name}"
        );
    }
    let is_alone = group::others(db, app)?.is_empty();
    let whose = if is_alone { "one of this core's contacts" } else { "a contact of any machine of this group" };
    Err(Error::Invalid(format!("contact: {name} is not {whose}; see boite threads contacts")))
}

/// One that this machine is linked to.
pub fn own(db: &Db, name: &str) -> Result<Known> {
    if let Some(known) = named(db, name)? {
        return Ok(known);
    }
    if let Some((name, machine)) = linked_elsewhere(db, name)? {
        refuse!("contact: {name} is linked to {machine}; ask it from a thread there");
    }
    Err(Error::Invalid(format!("contact: {name} is not one of this core's contacts; see boite threads contacts")))
}

/// The conversation that `<contact>/<id>` names.
pub fn target(db: &Db, app: &App, asked: &AskParams) -> Result<Option<(Known, Target)>> {
    let Some(target) = asked.target.as_deref().map(str::trim).filter(|target| !target.is_empty()) else {
        return Ok(None);
    };
    let parts = target.rsplit_once('/').and_then(|(name, id)| Some((name, id.parse().ok()?)));
    let Some((name, thread_id)) = parts.filter(|(name, _)| !name.is_empty()) else {
        return Err(Error::Invalid("target: expected <contact>/<thread-id>".into()));
    };
    Ok(Some((contact(db, app, name)?, Target { thread_id, title: None })))
}
