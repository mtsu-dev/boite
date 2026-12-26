//! All that one machine may ask of another, each with what goes there, what comes back and what does it here.

use super::{
    notify::{self, Delivered, Forwarded},
    roster::{Member, Roster},
    visits,
};
use crate::{
    App, builds,
    contacts::{copies, machines, mirror, relay, route, through},
    error::{Error, Result},
    mochis::afar::{self, here as guests, wire as steward},
    moves::{self, parcel},
    settings::there,
    talk::{abroad, mail, read::Query},
    team::far::{folders, here, news, threads, wire},
};
use api::{
    Done, Empty,
    agent::{AddedProject, Spawned},
    letters::Letter,
    talk::{Contact, Match, Transcript},
    team::{Models, ResultPage},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{
    Value,
    value::{RawValue, to_raw_value},
};

/// Something a machine asks of another.
pub trait Operation {
    const NAME: &'static str;
    type Body: Serialize + DeserializeOwned;
    type Answer: Serialize + DeserializeOwned;
}

/// One table of all that somebody may ask for, who asks, and what is said to one that asks for something else.
macro_rules! operations {
    ($from:ty, $unknown:path; $($(#[$doc:meta])* $name:ident = $wire:literal, $body:ty => $answer:ty, $run:path;)+) => {
        $(
            $(#[$doc])*
            pub struct $name;

            impl Operation for $name {
                const NAME: &'static str = $wire;
                type Body = $body;
                type Answer = $answer;
            }
        )+

        /// Does what another machine asks for.
        pub async fn run(app: &'static App, from: $from, operation: &str, body: &str) -> Result<Box<RawValue>> {
            match operation {
                $($wire => {
                    let body = serde_json::from_str::<$body>(body);
                    let body = body.map_err(|error| Error::Invalid(format!("{operation}: {error}")))?;
                    Ok(to_raw_value(&$run(app, from, body).await?)?)
                })+
                _ => Err($unknown(operation)),
            }
        }
    };
}

pub(crate) use operations;

operations! {
    Member, unknown;

    /// The list of the group: each side adds what the other knows.
    Sync = "group.sync", Roster => Told, sync;
    /// News for a device that is subscribed there.
    Push = "group.push", Forwarded => Delivered, notify::hear;
    /// The conversations there that agents may write to.
    Directory = "directory", Empty => Vec<Contact>, abroad::listed;
    /// Those of them that have some words.
    Search = "search", abroad::Words => Vec<Match>, abroad::searched;
    /// What was said in one.
    Read = "read", Query => Transcript, abroad::shown;
    /// A letter for one. Again, for how it stands.
    Deliver = "deliver", Letter => mail::Receipt, mail::receive;
    /// The same for a machine that sends each only once.
    Stands = "receipt", mail::Sent => mail::Receipt, mail::stands;
    /// One from there is read, or never will be. Its machine hears of it before it asks.
    Stood = "receipt.changed", mail::Receipt => Done, mail::heard;

    /// A child of a conversation here is to work there. Or whether it does.
    Start = "delegation.start", wire::Asked => Option<wire::Started>, here::start;
    /// How the children stand that work here for conversations there, and what they wrote.
    Report = "delegation.report", wire::Reports => news::Heard, news::heard;
    /// What a parent here says to its child there.
    Steer = "delegation.letter", wire::Words => wire::Receipt, here::letter;
    /// A page of what that child answered.
    Output = "delegation.read", wire::Page => ResultPage, here::read;
    /// Children there are to stop.
    Stop = "delegation.stop", wire::Stops => wire::Stopped, here::stop;
    /// Whether a child here that waited for its plan still is to go on.
    Resume = "delegation.resume", wire::GoesOn => wire::Allowed, here::goes_on;
    /// The models that a child could run on there.
    Catalog = "delegation.catalog", wire::Of => Models, here::catalog;
    /// An ordinary conversation is to start there.
    StartThread = "thread.start", wire::Brief => Spawned, threads::start;
    /// A folder there is to be a project.
    AddProject = "project.add", wire::Folder => AddedProject, folders::hear;
    /// One step of a conversation on its way there.
    MoveThread = "thread.move", moves::Asked => moves::Answer, moves::hear;
    /// A mochi, all of it but its files.
    MoveMochi = "bot.move", parcel::Parcel => parcel::Answer, moves::hear_mochi;
    /// Those, ahead of it.
    MochiFiles = "bot.move.files", parcel::Files => parcel::Held, moves::files;
    /// Who the mochis of the two machines are.
    Mochis = "bot.roster", steward::Cards => steward::Cards, afar::met;

    /// The mochis here that look after the projects there, and what they follow.
    Lease = "bot.lease", steward::Leases => steward::Page, guests::lease;
    /// The conversations of those projects, for one of them.
    BotThreads = "bot.threads", steward::Threads => steward::Rows, guests::threads;
    /// One of these conversations.
    BotThread = "bot.thread", steward::Thread => Value, guests::thread;
    /// Something is to be done with it.
    BotAct = "bot.act", steward::Act => steward::Done, guests::act;
    /// An answer to what it asks.
    BotAnswer = "bot.answer", steward::Answer => steward::Done, guests::answer;
    /// A letter for it.
    BotSend = "bot.send", steward::Send => steward::Sent, guests::send;
    /// A new one, in one of those projects.
    BotStart = "bot.start", steward::Start => Value, guests::start;
    /// What happened there in the conversations that the mochis of the other side follow.
    BotEvent = "bot.event", steward::Events => Value, afar::heard;

    /// Whether a project there can be opened to a contact that this machine is linked to.
    Project = "relay.project", copies::Of => copies::Named, copies::project;
    /// Whom this machine is linked to, and what there is open to them.
    Mirror = "relay.mirror", mirror::Told => copies::Heard, copies::hear;
    /// What one of them asks for.
    In = "relay.in", relay::In => Box<RawValue>, copies::asked;
    /// What an agent here asks of one that the other machine is linked to.
    Out = "relay.out", through::Out => Box<RawValue>, through::out;
    /// The same of one that nothing here is open to, and what it answers.
    Route = "contact.route", route::Asked => Box<RawValue>, route::hear;
    /// What waits there for the home of the mochis, or goes there from it: a contact too.
    ContactHand = "contact.hand", machines::Hand => machines::Answer, machines::hear;

    /// How a setting stands there that an agent asks about.
    SettingRead = "setting.read", there::Which => there::Stand, there::read;
    /// It changed there.
    SettingChanged = "setting.changed", there::Stand => Value, there::heard;

    /// A build of this machine is to run there: the [stream](crate::builds) that carries it opens with the answer.
    OpenBuilds = "builds.open", builds::Open => builds::Opened, builds::open;
}

fn unknown(operation: &str) -> Error {
    Error::Refused(format!("This machine does not know {operation}. Update it."))
}

/// The list as it is after that, or that whoever answers just learnt it is out.
#[derive(Serialize, Deserialize, Default)]
pub struct Told {
    #[serde(default, skip_serializing_if = "api::none")]
    pub roster: Option<Roster>,
    #[serde(default, skip_serializing_if = "api::is_false")]
    pub left: bool,
}

async fn sync(app: &'static App, from: Member, theirs: Roster) -> Result<Told> {
    theirs.check()?;
    // A machine that starts begins with this, and what was told to the Boite before may be lost on it.
    app.group.peers.lock().entry(from.card.core_id.clone()).or_default().builds = None;
    let roster = app.write(|tx| visits::absorb(tx, &from.card.core_id, &theirs))?;
    Ok(Told { left: roster.is_none(), roster })
}
