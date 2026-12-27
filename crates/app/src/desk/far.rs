//! The core of another machine of the group. The core of this computer passes on what the two say to each other, so the
//! window itself speaks to nobody else, and what leaves this computer leaves it as that core has it.

use super::{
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
    Here(Finder),
    Far(Far),
}

pub struct Far {
    /// The data folder of the core of this computer.
    home: PathBuf,
    /// What names the core of the other machine.
    core: String,
    /// It turned this window away.
    refused: bool,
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

impl Way {
    pub fn leads(&self) -> String {
        match self {
            Self::Here(_) => String::new(),
            Self::Far(far) => format!("/group/relay/{}", far.core),
        }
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

    /// Ends the core of this computer that says nothing. Nothing here ends another one: the next try has a new key.
    pub async fn kill(&mut self) {
        match self {
            Self::Here(finder) => finder.kill().await,
            Self::Far(far) if far.refused => forget(&far.home, &far.core),
            Self::Far(_) => {}
        }
    }
}

impl Far {
    pub const fn new(home: PathBuf, core: String) -> Self {
        Self { home, core, refused: false }
    }

    async fn find(&mut self) -> Result<Found, Away> {
        // Without the core of this computer nothing is known of the other one.
        let here = Record::read(&self.home).ok_or(Away::Looking)?;
        let stream = TcpStream::connect(here.address()).await.map_err(|_| Away::Looking)?;
        let found = match timeout(GREETS, self.join(&here, stream)).await {
            Ok(joined) => joined.map_err(|error| away(&error)),
            Err(_) => Err(Away::Off),
        };
        self.refused = matches!(found, Err(Away::Refused));
        if self.refused {
            folder(&self.home, &self.core).iter().for_each(|folder| copy::forget(folder));
        }
        found
    }

    async fn join(&self, here: &Record, stream: TcpStream) -> anyhow::Result<Found> {
        let gone = || Problem { code: code::UNAVAILABLE, message: String::new(), data: None };
        let folder = folder(&self.home, &self.core).ok_or_else(gone)?;
        let key = fs::read_to_string(folder.join(KEY)).ok().filter(|key| !key.is_empty());
        let ticket = if key.is_none() { Some(self.ticket(here).await?) } else { None };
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
            keep(&folder, &session.token)?;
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
