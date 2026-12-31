//! The way of a page to a core: the one that served it, or another one that it passes on to.

use super::{Desk, away::Away, release};
use crate::{
    browser::{self, page},
    kept::copy,
    tasks, vault,
};
use anyhow::{Context, Error};
use api::{
    PROTOCOL, Problem, code,
    core::{Greet, Hello, Named, Welcome},
    group::{GetTicket, TicketParams},
};
use client::{Client, Events};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    pin::pin,
    time::Duration,
};
use tokio::select;

/// How long the other machine may take to say hello: it has a few addresses to be tried at.
const GREETS: Duration = Duration::from_secs(12);

/// How long a page says nothing before it asks whether the core is there, and how long that one may take to answer: when
/// nothing else is on its way, when the page is seen again after a while, and when what comes first may be large.
const QUIET: Duration = Duration::from_secs(12);
const ANSWERS: Duration = Duration::from_secs(10);
const BACK: Duration = Duration::from_secs(4);
const BUSY: Duration = Duration::from_secs(25);

/// Which machine a phone is of, among what it keeps: it may go to another one.
pub const CORE: &str = "core";

pub type Found = (Client, Welcome, Events);

pub enum Way {
    /// With what the page keeps.
    Here(PathBuf),
    Far(Far),
}

pub struct Far {
    home: PathBuf,
    core: String,
}

/// What the other machine takes, and who this page is for the core that passes it on.
#[derive(Serialize)]
struct Passed<'a> {
    #[serde(flatten)]
    hello: Hello,
    relay: &'a str,
}

pub fn is_name(core: &str) -> bool {
    !core.is_empty() && core.bytes().all(|letter| letter.is_ascii_alphanumeric() || letter == b'-')
}

pub fn folder(home: &Path, core: &str) -> Option<PathBuf> {
    is_name(core).then(|| home.join("machines").join(core))
}

/// The key of a machine that left is worth nothing any more, and what it said is no more to be read here.
pub fn forget(home: &Path, core: &str) {
    page::drop(core);
    folder(home, core).iter().for_each(|folder| copy::forget(folder));
}

impl Far {
    pub const fn new(home: PathBuf, core: String) -> Self {
        Self { home, core }
    }

    async fn find(&self) -> Result<Found, Away> {
        let (origin, here, _) = known();
        let here = (&*origin, &*here.ok_or(Away::Off)?);
        let key = page::key(&self.core);
        let had_one = key.is_some();
        let mut found = self.reach(here, key).await;
        // The other machine ends the keys it gave when its address changes. Whoever the group still lets in has a new one.
        if had_one && matches!(found, Err(Away::Refused)) {
            found = self.reach(here, None).await;
        }
        if matches!(found, Err(Away::Refused)) && browser::origin() == origin {
            forget(&self.home, &self.core);
        }
        found
    }

    async fn reach(&self, here: (&str, &str), key: Option<String>) -> Result<Found, Away> {
        let (joins, late) = (pin!(self.join(here, key)), pin!(tasks::sleep(GREETS)));
        select! {
            joined = joins => joined.map_err(|error| match away(&error) {
                Away::Looking => Away::Off,
                away => away,
            }),
            () = late => Err(Away::Off),
        }
    }

    /// Says hello with the key it has, or else with what lets it in once. Another link may be given meanwhile: what lets
    /// this page in goes to its own core only.
    async fn join(&self, (origin, here): (&str, &str), key: Option<String>) -> anyhow::Result<Found> {
        let ticket = if key.is_none() {
            // What this machine has against it is no refusal of the other one.
            Some(self.ticket((origin, here)).await.map_err(|error| anyhow::anyhow!("{error:#}"))?)
        } else {
            None
        };
        let hello = Hello { token: key, ticket, ..hello() };
        let address = format!("{origin}/group/relay/{}", self.core);
        let (client, mut welcome, events) = Client::open(&address, &Passed { hello, relay: here }).await?;
        // The next one says hello with what this one was given.
        if let Some(session) = welcome.session.take().filter(|_| browser::origin() == origin) {
            page::keep_of(&self.core, &session.token);
        }
        Ok((client, welcome, events))
    }

    /// What lets this page in there, once.
    async fn ticket(&self, (origin, here): (&str, &str)) -> anyhow::Result<String> {
        let hello = Hello { token: Some(here.into()), ..hello() };
        let (client, ..) = Client::open(origin, &hello).await.context("the core of this page")?;
        let ticket = client.call::<GetTicket>(&TicketParams { core_id: self.core.clone(), url: None }).await;
        client.close().await;
        Ok(ticket?.ticket)
    }
}

/// Where the core of this page is, with what lets the page in there. A link may name another one between two of these.
fn known() -> (String, Option<String>, Option<(String, String)>) {
    loop {
        let read = (browser::origin(), browser::token(), page::grant());
        if browser::origin() == read.0 {
            return read;
        }
    }
}

/// What a page says of itself, to whichever core.
fn hello() -> Hello {
    Hello {
        token: None,
        nonce: None,
        grant: None,
        device: None,
        ticket: None,
        protocol_version: PROTOCOL,
        client: Named { name: "app".into(), version: release().into(), device: None },
        accepts: vec![],
    }
}

impl Way {
    pub fn here(desk: &Desk) -> Self {
        Self::Here(desk.folder.clone())
    }

    pub fn leads(&self) -> String {
        match self {
            Self::Here(_) => String::new(),
            Self::Far(Far { core, .. }) => format!("/group/relay/{core}"),
        }
    }

    pub async fn find(&mut self, say: &impl Fn(Away)) -> Result<Found, Away> {
        let home = match self {
            Self::Far(far) => return far.find().await,
            Self::Here(home) => &*home,
        };
        loop {
            // What was said last is of another machine.
            if page::is_led() {
                say(Away::Looking);
            }
            // It may be given another link meanwhile, and what comes of this one is then nothing to show.
            let (origin, given) = (browser::origin(), page::grant());
            let is_left = || browser::origin() != origin || page::grant().is_some_and(|now| Some(now) != given);
            let mut tries = pin!(Self::try_here(home));
            loop {
                select! {
                    found = &mut tries => {
                        if is_left() {
                            break;
                        }
                        return found;
                    }
                    () = page::is_back() => {
                        if is_left() {
                            break;
                        }
                    }
                }
            }
        }
    }

    async fn try_here(home: &Path) -> Result<Found, Away> {
        let (origin, token, grant) = known();
        let granted = || grant.iter().for_each(|(grant, _)| page::granted(grant));
        let mut found = Err(Away::Refused);
        if let Some((grant, nonce)) = grant.clone() {
            found = open(&origin, &Hello { grant: Some(grant), nonce: Some(nonce), ..hello() }).await;
        }
        // A link that is worth nothing any more takes nothing from a device that was let in before.
        let is_known = grant.is_none() || token.is_some();
        if is_known && matches!(found, Err(Away::Refused)) {
            found = open(&origin, &Hello { token: token.clone(), ..hello() }).await;
        }
        match &found {
            Ok((_, welcome, _)) => {
                // A phone may have gone to another machine meanwhile, which is not to have the key of this one.
                if let Some(session) = &welcome.session {
                    // The same one may have another address.
                    let is_same = browser::kept(CORE).is_some_and(|core| core == welcome.core.core_id);
                    page::keep(&origin, &session.token, is_same);
                }
                granted();
            }
            Err(Away::Refused) => {
                granted();
                page::lose(token.as_deref());
                // What was written here and not sent stays: this device may be let in again. A link that is worth
                // nothing says nothing of the machine before.
                if token.is_some() {
                    let known = if cfg!(target_os = "android") { browser::kept(CORE) } else { None };
                    known.as_deref().or(vault::OWN).into_iter().for_each(|own| forget(home, own));
                }
                // The other machines let it in for this one, and what they said is no more to be read here either.
                page::cores().iter().for_each(|core| forget(home, core));
            }
            Err(_) => {}
        }
        // A page has no core to begin: one that does not answer is as far as another machine.
        found.map_err(|away| if away == Away::Looking { Away::Off } else { away })
    }

    pub async fn is_well(&self) -> bool {
        true
    }

    pub const fn is_silent(&self) -> Away {
        Away::Off
    }

    pub async fn kill(&mut self) {}
}

/// Goes to the core that served this page.
async fn open(origin: &str, hello: &Hello) -> Result<Found, Away> {
    if origin.is_empty() {
        // A phone that no link brought to a machine yet.
        return Err(Away::Refused);
    }
    let (opens, late) = (pin!(Client::open(origin, hello)), pin!(tasks::sleep(GREETS)));
    select! {
        opened = opens => opened.map_err(|error| away(&error)),
        () = late => Err(Away::Looking),
    }
}

/// Until the other side answers no more. Nobody tells a page that its way there broke: a phone slept, or went to another
/// network.
pub async fn is_cut(client: Client) {
    let origin = browser::origin();
    loop {
        let is_back = select! {
            () = page::is_back() => true,
            () = tasks::sleep(QUIET) => false,
        };
        if browser::origin() != origin {
            return;
        }
        if page::is_hidden() {
            continue;
        }
        let patience = match (client.awaits(), is_back) {
            (true, _) => BUSY,
            (_, true) => BACK,
            _ => ANSWERS,
        };
        let hello = hello();
        select! {
            _ = client.call::<Greet>(&hello) => {}
            () = tasks::sleep(patience) => return,
        }
    }
}

/// Until it is worth looking for the core at once.
pub async fn is_back() {
    page::is_back().await;
}

fn away(error: &Error) -> Away {
    match error.downcast_ref::<Problem>().map(|problem| problem.code) {
        Some(code::UNAUTHORIZED) => Away::Refused,
        Some(code::INVALID_PARAMS | code::INVALID_REQUEST) => Away::Apart,
        _ => Away::Looking,
    }
}
