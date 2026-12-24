//! What the two sides tell each other whenever it changes: what they call themselves, what their Boite can do, where
//! this one answers now, and which projects are open.

use super::{DOCUMENT, Known, change, face, funnel, get, invite, lan, list, operator, own, reach};
use crate::{
    App,
    error::{Error, Result},
    group,
    words::text,
};
use api::contacts::{Bot, Capabilities, Contact, Offer, Role, SharedProject};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Where the address is that a refusal names.
const FIELD: &str = "sync.origin";
/// How many projects one side opens to the other.
const OFFERS: usize = 256;
/// How long the names in it are, in characters.
const ID: usize = 128;
const NAME: usize = 200;
/// What this Boite does with a contact. A name says one thing for ever: the other side does without what is not here.
/// `contactsBot` is a Boite that tells a conversation from a project in what it is asked, with a mochi or without.
/// With the last three it [follows](super::follow) a contact to another machine of its group.
const ABLE: [&str; 8] = [
    "directMessages",
    "operatorChat",
    "humanLetters",
    "contactsBot",
    "sharedProjects",
    "groupLink",
    "guestSeat",
    "moveCheck",
];

#[derive(Default, Serialize, Deserialize)]
pub struct News {
    offers: Vec<Offer>,
    #[serde(default)]
    capabilities: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "api::none")]
    bot: Option<Bot>,
    /// From the side that is called.
    #[serde(default, skip_serializing_if = "api::none")]
    origin: Option<Origin>,
    /// The name of its group, or of its machine: a contact sees one or the other.
    #[serde(default, skip_serializing_if = "api::none")]
    group: Option<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    machine: Option<String>,
}

/// Where it answers, by each road that leads there.
#[derive(Default, Serialize, Deserialize)]
struct Origin {
    #[serde(default, skip_serializing_if = "api::none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    internet: Option<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    lan: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Heard {
    pub ok: bool,
}

/// What this machine has to tell a contact.
pub async fn news(app: &'static App, known: &Known) -> Result<News> {
    let origin = match known.role {
        Role::Host => Some(Origin {
            // Its share stands already.
            url: invite::own_url(app, &own(app).await, false).ok(),
            internet: funnel::shown(app).map(|funnel| funnel.url),
            lan: lan::url(app).filter(|_| known.lan),
        }),
        Role::Guest => None,
    };
    let (group, offers, bot) =
        app.read(|view| Ok((face(view)?, reach::offers(view, &app.keys.id, known)?, operator::shown(view)?)))?;
    Ok(News {
        offers,
        capabilities: ABLE.iter().map(|name| (name.to_string(), 1.into())).collect(),
        bot,
        origin,
        machine: group.is_none().then(group::own_name),
        group,
    })
}

pub async fn hear(app: &'static App, from: Known, news: News) -> Result<Heard> {
    let News { offers, capabilities, bot, origin, group, machine } = news;
    if offers.len() > OFFERS {
        return Err(Error::Invalid(format!("sync.offers: expected up to {OFFERS} projects")));
    }
    offers.iter().try_for_each(named)?;
    let bot = bot.map(shown).transpose()?;
    let own = |offer: &Offer| {
        let is_own =
            |shared: &SharedProject| shared.owner_core_id == from.core_id && shared.project_id == offer.project_id;
        offer.shared_project.as_ref().is_none_or(is_own)
    };
    if !offers.iter().all(own) {
        return Err(Error::Refused("sync.offers: expected the contact owner and matching project id".into()));
    }
    let is_known = |(name, version): &(String, Value)| ABLE.contains(&&**name) && *version == 1;
    let spoken = capabilities.into_iter().filter(is_known).map(|(name, _)| (name, 1));
    let capabilities = Some(spoken.collect::<Capabilities>()).filter(|all| !all.is_empty());
    let origin = origin.filter(|_| from.role == Role::Guest).and_then(|origin| moved(&from, origin));
    let group = group.map(|name| invite::machine(&name, "sync.group")).transpose()?;
    let machine = machine.map(|name| invite::machine(&name, "sync.machine")).transpose()?;
    app.write(|tx| {
        let before = get(tx, &from.core_id)?;
        let mut after =
            Known { shown: Contact { offers, capabilities, bot, ..before.shown.clone() }, ..before.clone() };
        if let Some(name) = group.clone().or(machine) {
            if after.name == after.machine {
                after.name.clone_from(&name);
            }
            after.machine = name;
        }
        after.group = group;
        if origin.is_some() {
            after.url.clone_from(&origin);
            after.announced = origin;
        }
        // It says all of it at every link, and mostly nothing changed.
        if after != before {
            change(tx, &from.core_id, |known| {
                *known = after;
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(Heard { ok: true })
}

/// What it opens is kept, and shown to people and agents here: it has no more words than a project has.
fn named(offer: &Offer) -> Result<()> {
    text("sync.offers.projectId", &offer.project_id, ID, true)?;
    text("sync.offers.name", &offer.name, NAME, true)?;
    match &offer.shared_project {
        Some(shared) => text("sync.offers.sharedProject.coreId", &shared.core_id, ID, true).map(drop),
        None => Ok(()),
    }
}

/// The same of the mochi that speaks for it.
fn shown(bot: Bot) -> Result<Bot> {
    let title = text("sync.bot.title", &bot.title, NAME, true)?;
    Ok(Bot { thread_id: text("sync.bot.threadId", &bot.thread_id, ID, true)?, title })
}

/// Another address on the road that this contact is called by. What it says again changes nothing: the owner may have
/// written another one since.
fn moved(known: &Known, origin: Origin) -> Option<String> {
    let url = match known.url.as_deref()? {
        // Nobody else is moved into a local network.
        url if known.lan && lan::is_local(url) => lan::origin(&origin.lan?, FIELD),
        url if url.starts_with("https:") => invite::origin(&origin.internet?, FIELD),
        _ => invite::origin(&origin.url?, FIELD),
    };
    let url = url.ok()?;
    let told = known.announced.as_ref().or(known.url.as_ref());
    (told != Some(&url)).then_some(url)
}

/// The contact heard what it had to, unless more changed meanwhile.
pub fn told(app: &'static App, known: &Known) -> Result<()> {
    app.write(|tx| {
        let pending = known.sync_pending;
        let mut list = list(tx)?;
        let same = list.iter_mut().find(|other| other.core_id == known.core_id && other.sync_pending == pending);
        if let Some(known) = same {
            known.sync_pending = 0;
            tx.put_document(DOCUMENT, &list)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_contact_names_is_no_longer_than_a_name() {
        let shared = |core_id: String| {
            Some(SharedProject { owner_core_id: "them".into(), core_id, project_id: "their-project".into() })
        };
        let offer = |project_id: String, name: String, shared_project| Offer { project_id, name, shared_project };
        let (id, name) = ("i".repeat(ID), "n".repeat(NAME));
        assert!(named(&offer(id.clone(), name.clone(), shared(id.clone()))).is_ok());
        for wrong in [
            offer(id.clone() + "i", name.clone(), None),
            offer(String::new(), name.clone(), None),
            offer(id.clone(), name.clone() + "n", None),
            offer(id.clone(), " ".into(), None),
            offer(id.clone(), name.clone(), shared(id.clone() + "i")),
        ] {
            assert!(named(&wrong).is_err(), "{wrong:?}");
        }
        assert!(shown(Bot { thread_id: id.clone(), title: name.clone() }).is_ok());
        assert!(shown(Bot { thread_id: id.clone(), title: name + "n" }).is_err());
        assert!(shown(Bot { thread_id: id + "i", title: "Operator".into() }).is_err());
    }
}
