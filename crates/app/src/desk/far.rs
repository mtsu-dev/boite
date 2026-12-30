//! The core of another machine of the group. The core of this computer passes on what the two say to each other, so the
//! window itself speaks to nobody else, and what leaves this computer leaves it as that core has it.

use super::{
    Desk,
    away::Away,
    finder::{Finder, Found},
    record::Record,
};
use crate::kept::copy;
use api::{
    PROTOCOL, Problem, code,
    core::{Endpoint, Hello, Named},
    group::{GetTicket, TicketParams},
};
use client::Client;
use serde::Serialize;
use std::{
    fs,
    future::pending,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{net::TcpStream, time::timeout};

/// How long the other machine may take to say hello: it has a few addresses to be tried at.
const GREETS: Duration = Duration::from_secs(12);
/// The folder of what the window keeps of each of the others, beside what the core keeps, and the key in it.
const FOLDER: &str = "machines";
const KEY: &str = "key";
const NEW: &str = "key.new";

/// A way to a core.
pub enum Way {
    Here(Box<Finder>),
    Far(Far),
}

pub struct Far {
    /// The data folder of the core of this computer.
    home: PathBuf,
    /// What names the core of the other machine.
    core: String,
}

/// What the other machine takes, and who the window is for the core that passes it on.
#[derive(Serialize)]
struct Passed<'a> {
    #[serde(flatten)]
    hello: Hello,
    relay: &'a str,
}

/// Where the window keeps something of another machine. What names one comes from the group, and is no path.
pub fn folder(home: &Path, core: &str) -> Option<PathBuf> {
    let is_name = !core.is_empty() && core.bytes().all(|letter| letter.is_ascii_alphanumeric() || letter == b'-');
    is_name.then(|| home.join(FOLDER).join(core))
}

/// The key of a machine that left is worth nothing any more, and what it said is no more to be read here.
pub fn forget(home: &Path, core: &str) {
    if let Some(folder) = folder(home, core) {
        let _ = fs::remove_file(folder.join(KEY));
        copy::forget(&folder);
    }
}

/// Until the other side answers no more, for whom the system does not tell. It does here.
pub async fn is_cut(_: Client) {
    pending().await
}

/// Until it is worth looking for the core at once.
pub async fn is_back() {
    pending().await
}

impl Way {
    /// To the core of this computer.
    pub fn here(desk: &Desk) -> Self {
        Self::Here(Box::new(Finder::new(desk)))
    }

    pub fn leads(&self) -> String {
        match self {
            Self::Here(_) => String::new(),
            Self::Far(far) => format!("/group/relay/{}", far.core),
        }
    }

    /// Which machine this is the way to.
    pub fn place(&self) -> String {
        self.leads()
    }

    pub async fn find(&mut self, say: &impl Fn(Away)) -> Result<Found, Away> {
        match self {
            Self::Here(finder) => finder.find(say).await,
            Self::Far(far) => far.find().await,
        }
    }

    /// Whether the core still answers. The one that passes on what another says ends that by itself.
    pub async fn is_well(&self) -> bool {
        if let Self::Here(finder) = self { finder.is_well().await } else { true }
    }

    pub fn is_silent(&self) -> Away {
        if let Self::Here(finder) = self { finder.is_silent() } else { Away::Off }
    }

    /// Ends the core of this computer that says nothing. Nothing here ends another one.
    pub async fn kill(&mut self) {
        if let Self::Here(finder) = self {
            finder.kill().await;
        }
    }
}

impl Far {
    pub const fn new(home: PathBuf, core: String) -> Self {
        Self { home, core }
    }

    async fn find(&self) -> Result<Found, Away> {
        // Without the core of this computer nothing is known of the other one.
        let here = Record::read(&self.home).ok_or(Away::Looking)?;
        let folder = folder(&self.home, &self.core).ok_or(Away::Off)?;
        let key = fs::read_to_string(folder.join(KEY)).ok().filter(|key| !key.is_empty());
        let had_one = key.is_some();
        let mut found = self.reach(&here, &folder, key).await;
        // The other machine ends the keys it gave when its address changes. Whoever the group still lets in has a new one.
        if had_one && matches!(found, Err(Away::Refused)) {
            found = self.reach(&here, &folder, None).await;
        }
        if matches!(found, Err(Away::Refused)) {
            forget(&self.home, &self.core);
        }
        found
    }

    async fn reach(&self, here: &Record, folder: &Path, key: Option<String>) -> Result<Found, Away> {
        let stream = TcpStream::connect(here.address()).await.map_err(|_| Away::Looking)?;
        let joined = timeout(GREETS, self.join(here, folder, (stream, key))).await.map_err(|_| Away::Off)?;
        joined.map_err(|error| away(&error))
    }

    /// Says hello with the key it has, or else with what lets it in once.
    async fn join(
        &self,
        here: &Record,
        folder: &Path,
        (stream, key): (TcpStream, Option<String>),
    ) -> anyhow::Result<Found> {
        let ticket = if key.is_none() {
            // What this computer has against it is no refusal of the other machine.
            Some(self.ticket(here).await.map_err(|error| anyhow::anyhow!("{error:#}"))?)
        } else {
            None
        };
        let client = Named { name: "app".into(), version: env!("CARGO_PKG_VERSION").into(), device: None };
        let hello = Hello {
            token: key,
            grant: None,
            nonce: None,
            device: None,
            ticket,
            protocol_version: PROTOCOL,
            client,
            accepts: vec![],
        };
        let address = here.address();
        stream.set_nodelay(true)?;
        let url = format!("http://{address}/group/relay/{}", self.core);
        let passed = Passed { hello, relay: &here.token };
        let (client, mut welcome, events) = Client::over(stream, &url, &passed).await?;
        // The next one says hello with what this one was given.
        if let Some(session) = welcome.session.take() {
            keep(folder, &session.token)?;
        }
        // It is reached where the core of this computer is.
        let (host, port) = address.rsplit_once(':').unwrap_or((&address, ""));
        welcome.core.endpoint = Endpoint { host: host.trim_matches(['[', ']']).into(), port: port.parse()? };
        Ok((client, welcome, events))
    }

    /// What lets this window in there, once.
    async fn ticket(&self, here: &Record) -> anyhow::Result<String> {
        let (client, ..) = Client::connect(&format!("http://{}", here.address()), &here.token, "app").await?;
        let ticket = client.call::<GetTicket>(&TicketParams { core_id: self.core.clone(), url: None }).await;
        client.close().await;
        Ok(ticket?.ticket)
    }
}

/// What a refusal says of the machine.
fn away(error: &anyhow::Error) -> Away {
    match error.downcast_ref::<Problem>().map(|problem| problem.code) {
        Some(code::UNAUTHORIZED) => Away::Refused,
        Some(code::INVALID_PARAMS | code::INVALID_REQUEST) => Away::Apart,
        _ => Away::Off,
    }
}

/// All of it or nothing, for this user alone.
fn keep(folder: &Path, key: &str) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let new = folder.join(NEW);
    // One that a window left when it was cut has the rights it was made with.
    let _ = fs::remove_file(&new);
    let mut file = fs::OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    file.open(&new)?.write_all(key.as_bytes())?;
    fs::rename(new, folder.join(KEY))
}
