//! What two machines of a group say to each other of a contact that goes from one to the other, as every version of Boite
//! says it.

use super::{Card, Known, follow::Place, invite, messages, relations, relay, requests::Kept};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member},
    store::Db,
    words,
};
use api::{
    Time,
    contacts::{Direction, Near, Relation},
    letters::{Correspondent, End},
};
use serde::{Deserialize, Serialize};

/// How many projects, and how many requests, a contact comes with.
const MOST: usize = 256;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    /// The machine lets go only once the contact is here. The first ones did not say so.
    #[serde(default)]
    pub prepare: bool,
    /// The contact had both machines already, and says by this name that they are one now.
    #[serde(default, skip_serializing_if = "api::none")]
    pub moved: Option<String>,
    pub contact: Known,
    #[serde(default)]
    pub requests: Vec<Kept>,
    /// The first versions said nothing of them.
    #[serde(default, skip_serializing_if = "api::none")]
    pub relations: Option<Vec<Touch>>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub seat: Option<Seat>,
}

/// Two conversations in touch, with the machine where the near one is, and the id it has there.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Touch {
    pub id: String,
    #[serde(default, skip_serializing_if = "api::none")]
    pub member: Option<String>,
    pub local: Near,
    pub remote: Correspondent,
    pub request_id: String,
}

/// Where the machine before calls the contact.
#[derive(Clone, Serialize, Deserialize)]
pub struct Seat {
    pub url: String,
}

#[derive(Serialize, Deserialize)]
pub struct Batch {
    pub contact: String,
    pub inbox: String,
    pub messages: Vec<messages::Moved>,
}

#[derive(Serialize, Deserialize)]
pub struct Of {
    pub contact: String,
}

#[derive(Serialize, Deserialize)]
pub struct Since {
    pub contact: String,
    /// When it came in. One that was removed and came back is another.
    pub admission: Time,
}

/// Which of these it comes with depends on what the other machine [asked](super::machines::Hand).
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Answer {
    #[serde(skip_serializing_if = "api::is_false")]
    pub ok: bool,
    /// Where the messages go.
    #[serde(skip_serializing_if = "api::none")]
    pub inbox: Option<String>,
    #[serde(skip_serializing_if = "api::none")]
    pub card: Option<Place>,
    #[serde(skip_serializing_if = "api::none")]
    pub signature: Option<String>,
    /// The contact is here already.
    #[serde(skip_serializing_if = "api::is_false")]
    pub held: bool,
    #[serde(skip_serializing_if = "api::is_false")]
    pub linked: bool,
    #[serde(skip_serializing_if = "api::none")]
    pub merge_id: Option<String>,
    #[serde(skip_serializing_if = "api::none")]
    pub seat: Option<String>,
    #[serde(skip_serializing_if = "api::none")]
    pub handing: Option<bool>,
    /// Whether an Operator lives there.
    #[serde(skip_serializing_if = "api::none")]
    pub bot: Option<bool>,
}

impl Offer {
    /// What `from` handed over in the names that hold at this machine, if all of it makes sense.
    pub fn checked(self, db: &Db, app: &App, from: &Member) -> Result<Self> {
        let Self { prepare, moved, mut contact, mut requests, mut relations, seat } = self;
        let from = &from.card.core_id;
        let (core_id, machine) = (contact.core_id.clone(), contact.machine.clone());
        let said = Card { core_id, public_key: contact.public_key.clone(), sealed: contact.sealed.clone(), machine };
        let Card { core_id: id, machine, .. } = invite::checked(said, "hand.contact")?;
        if id == app.keys.id || group::member(db, &id).is_ok() {
            refuse!("hand.contact: that core is a machine of this group");
        }
        if [contact.grants.len(), contact.offers.len(), requests.len()].iter().any(|count| *count > MOST) {
            return Err(Error::Invalid(format!("hand.contact: expected up to {MOST} grants, offers and requests")));
        }
        (contact.name, contact.machine) = (words::text("hand.contact.name", &contact.name, 100, true)?, machine);
        for grant in &mut contact.grants {
            let machine = grant.machine.take().unwrap_or_else(|| from.clone());
            if machine == app.keys.id {
                grant.name = None;
            } else {
                grant.name.get_or_insert_with(|| grant.project_id.clone());
                grant.machine = Some(machine);
            }
        }
        requests.retain(|request| request.shown.core_id == id);
        for request in &mut requests {
            if let Some(target) = request.shown.target.as_mut().filter(|_| request.shown.direction == Direction::In) {
                target.thread_id = place(db, app, from, &target.thread_id).unwrap_or(target.thread_id.clone());
            }
        }
        for one in relations.iter_mut().flatten() {
            let member = one.member.take().unwrap_or_else(|| from.clone());
            one.local.thread_id = place(db, app, &member, &one.local.thread_id)?;
            if one.remote.core_id != id || one.id.len() > 100 {
                return Err(Error::Invalid("hand.relations: expected conversations of that contact".into()));
            }
        }
        // A request that led to one of them has the name that its conversation goes by here. The others are over.
        for request in &mut requests {
            let met = request.shown.relation.take();
            let place = |one: &Relation| relations.iter().flatten().find(|touch| touch.id == one.id);
            request.shown.relation = met.and_then(|one| Some(Relation { local: place(&one)?.local.clone(), ..one }));
        }
        relations::check_room(relations.as_ref().map_or(0, Vec::len), &contact.name)?;
        let seat = seat.map(|seat| invite::origin(&seat.url, "hand.seat.url")).transpose()?.map(|url| Seat { url });
        Ok(Self { prepare, moved, contact, requests, relations, seat })
    }
}

/// What a contact calls a conversation of a machine of the group once it goes through this one.
fn place(db: &Db, app: &App, machine: &str, thread: &End) -> Result<End> {
    if thread.as_str().contains(relay::MARK) {
        return Err(Error::Invalid("hand.relations: expected the id that a conversation has on its machine".into()));
    }
    if machine == app.keys.id {
        return Ok(thread.clone());
    }
    group::member(db, machine)?;
    relay::alias(machine, thread)
}
