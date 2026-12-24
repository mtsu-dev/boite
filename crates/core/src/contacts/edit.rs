//! What the owner changes of a contact: its name, whether it is trusted, where it answers, and that it is one at all.

use super::{
    GONE, Known, change, check, flags, get, handing, held, invite, keep, lan, link, list, machines, mail, messages,
    operator, reach, relations, requests, shared, shown,
};
use crate::{
    error::{Error, Result},
    policy,
    router::Ctx,
    store::Tx,
    words,
};
use api::{
    DONE, Done,
    contacts::{Contact, ContactParams, Role, UpdateParams},
    policy::Rule,
};
use serde_json::json;

pub async fn update(
    Ctx { app, .. }: Ctx,
    UpdateParams { core_id: id, name, trusted, url }: UpdateParams,
) -> Result<Contact> {
    let before = app.read(|view| {
        if trusted == Some(true) || url.is_some() {
            check(view)?;
        }
        get(view, &id)
    })?;
    let name = name.map(|name| words::text("name", &name, 100, true)).transpose()?;
    let url = match url {
        Some(_) if before.role == Role::Host => return Err(is_called()),
        Some(url) => Some(repaired(&before, url.trim()).await?),
        None => None,
    };
    let known = app.write(|tx| {
        if url.is_some() {
            check(tx)?;
        }
        let is_other = |other: &&Known| other.core_id != id;
        if let Some(name) = &name
            && list(tx)?.iter().filter(is_other).any(|other| other.name.to_lowercase() == name.to_lowercase())
        {
            return Err(Error::Invalid("name: expected a name no other contact has".into()));
        }
        let mut is_renamed = false;
        let known = change(tx, &id, |known| {
            if let Some(url) = &url {
                // The other side may have taken the call meanwhile.
                if known.role == Role::Host {
                    return Err(is_called());
                }
                let before = known.url.replace(url.clone());
                known.announced = known.announced.take().or(before);
                known.lan &= lan::is_local(url);
            }
            is_renamed = name.as_ref().is_some_and(|name| *name != known.name);
            known.name = name.unwrap_or_else(|| known.name.clone());
            known.trusted = trusted.unwrap_or(known.trusted);
            Ok(())
        })?;
        if is_renamed {
            relations::rename(tx, &id, &known.name)?;
            requests::rename(tx, &id, &known.name)?;
        }
        if trusted == Some(true) {
            held::release(tx, &id)?;
            operator::trusted(tx, &known)?;
        }
        if url.is_some() {
            let id = id.clone();
            tx.then(move |app| link::call_again(app, &id));
        }
        Ok(known)
    })?;
    app.read(|view| shown(app, view, &known))
}

/// Where its owner says that a contact answers now. An address of a local network is for one that came by it.
async fn repaired(known: &Known, url: &str) -> Result<String> {
    if known.lan && lan::is_local(url) {
        policy::check(Rule::NetworkLan)?;
        let url = lan::origin(url, "url")?;
        lan::check(&url, "url")?;
        return Ok(url);
    }
    let url = invite::origin(url, "url")?;
    invite::check_name(&url, "url").await?;
    Ok(url)
}

/// A contact that dials this core has no address here.
fn is_called() -> Error {
    let why = "url: this contact dials this core, which keeps no address for it; change it on the contact's side";
    Error::Because(why.into(), json!({ "field": "url" }))
}

pub fn remove(tx: &mut Tx, ContactParams { core_id: id }: ContactParams) -> Result<Done> {
    let known = get(tx, &id)?;
    handing::removed(tx, &known)?;
    forget(tx, &id)?;
    Ok(DONE)
}

/// It is no contact of this machine any more, and nothing here waits for it.
pub fn forget(tx: &mut Tx, id: &str) -> Result<()> {
    let mut list = list(tx)?;
    list.retain(|contact| contact.core_id != id);
    keep(tx, &list)?;
    messages::forget(tx, id)?;
    relations::forget(tx, id)?;
    requests::forget(tx, id)?;
    flags::cut(tx, id, None)?;
    reach::forget(tx, id, |_, _| Ok(true))?;
    reach::shut(tx, id, GONE)?;
    mail::forget(tx, id)?;
    shared::forget(tx, id)?;
    let gone = id.to_string();
    tx.then(move |app| link::close(app, &gone));
    machines::look(tx)
}
