//! The core of a data folder: the one that runs there, or a new one. It outlives the window.

use super::{
    Desk,
    away::Away,
    diary,
    http::ask,
    program,
    record::{Record, Starting, is_held, is_left},
    update::stop::Gate,
};
use anyhow::Result;
use api::core::Welcome;
use client::{Client, Events};
use serde::Deserialize;
use serde_json::json;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    process::Child,
    time::{Instant, sleep, timeout},
};

/// How long a core may take to say that it is well.
const WELL: Duration = Duration::from_millis(500);
/// How long one may take before it answers, and one that says what it is at.
const STARTS: Duration = Duration::from_secs(60);
const WORKS: Duration = Duration::from_secs(30 * 60);
/// How long one that was there may take to answer again, or to be gone.
const SETTLES: Duration = Duration::from_secs(3);
/// How long one may take to say whether it ends, and then to end, and one that is ended.
const AGREES: Duration = Duration::from_secs(12);
const ENDS: Duration = Duration::from_secs(60);
const DIES: Duration = Duration::from_secs(5);
/// Between two looks at one that starts.
const LOOK: Duration = Duration::from_millis(20);
/// How many cores of another release this window asks to end: whatever it finds next is the one to have.
const REPLACES: u8 = 1;

pub type Found = (Client, Welcome, Events);

pub struct Finder {
    folder: PathBuf,
    /// What it starts, if it may.
    program: Option<PathBuf>,
    replaces: bool,
    /// The one it started.
    child: Option<Child>,
    replaced: u8,
    /// The core that died and left where it answered. Windows takes seconds to say that nobody does any more.
    dead: Option<(u32, u16)>,
    /// Whether the window was connected before.
    known: bool,
    gate: Arc<Gate>,
}

#[derive(Deserialize)]
struct Health {
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    version: String,
}

/// The release this window came with.
pub(super) fn release() -> &'static str {
    option_env!("BOITE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

impl Finder {
    pub fn new(desk: &Desk) -> Self {
        let (folder, program) = (desk.folder.clone(), desk.program.clone());
        let (replaces, gate) = (desk.replaces && program.is_some(), desk.gate.clone());
        Self { folder, replaces, program, child: None, replaced: 0, dead: None, known: false, gate }
    }

    /// Connects to the core that runs, or to one it starts. `say` hears what takes time.
    pub async fn find(&mut self, say: &impl Fn(Away)) -> Result<Found, Away> {
        self.gate.opens().await;
        let within = if self.known { SETTLES } else { STARTS };
        self.dead =
            is_left(&self.folder).then(|| Record::read(&self.folder)).flatten().map(|core| (core.pid, core.port));
        if let Some(core) = self.answers().await {
            if !self.is_other(&core.1) || !self.gives_place(&core.0).await? {
                return self.join(&core.0).await;
            }
        } else if is_held(&self.folder)
            && let Some(record) = self.wait(within, None, say).await?
        {
            return self.join(&record).await;
        }
        let Some(program) = &self.program else {
            return Err(if self.known { Away::Looking } else { Away::Missing });
        };
        say(Away::Starting);
        let (child, begins) = program::start(program, &self.folder)
            .map_err(|error| Away::Failed(format!("{}: {error}", program.display())))?;
        self.child = Some(child);
        match self.wait(STARTS, Some(begins), say).await? {
            Some(record) => self.join(&record).await,
            None => Err(Away::Looking),
        }
    }

    /// The core that answers, and what it says of itself.
    async fn answers(&self) -> Option<(Record, Health)> {
        let record = Record::read(&self.folder).filter(|core| self.dead != Some((core.pid, core.port)))?;
        let (status, said) = ask(&record.address(), "GET /health", &record.token, WELL).await?;
        let health: Health = serde_json::from_str(&said).ok()?;
        (status == 200 && health.pid == record.pid).then_some((record, health))
    }

    /// Whether this core is of another release, and this window has the one to put in its place.
    fn is_other(&self, core: &Health) -> bool {
        self.replaces && self.child.is_none() && self.replaced < REPLACES && core.version != release()
    }

    async fn join(&mut self, record: &Record) -> Result<Found, Away> {
        let url = format!("http://{}", record.address());
        let joined = timeout(STARTS, Client::connect(&url, &record.token, "shell")).await;
        let joined = joined.map_err(|_| self.silent())?;
        let found = joined.map_err(|error| Away::Failed(format!("{error:#}")))?;
        if self.child.is_none() && !self.known {
            diary::note(
                &self.folder,
                ("core", "shell.core.attached"),
                &format!("attached to the running core pid {} on port {}", record.pid, record.port),
                json!({ "pid": record.pid, "port": record.port }),
            );
        }
        self.known = true;
        Ok(found)
    }

    fn silent(&self) -> Away {
        Away::Silent(self.child.is_some())
    }

    /// Waits for the core that has the folder, or for the one just started, whose words begin there. Nothing when that
    /// core is gone.
    async fn wait(
        &mut self,
        within: Duration,
        begins: Option<u64>,
        say: &impl Fn(Away),
    ) -> Result<Option<Record>, Away> {
        let (began, mut limit) = (Instant::now(), within);
        let mut look = LOOK;
        loop {
            if let Some((record, _)) = self.answers().await {
                return Ok(Some(record));
            }
            let ended = self.child.as_mut().and_then(|child| child.try_wait().ok().flatten());
            if let Some(status) = ended {
                self.child = None;
                // Another one may have been faster, whoever started it.
                if !is_held(&self.folder) {
                    return begins
                        .map_or(Ok(None), |begins| Err(Away::Failed(program::why(&self.folder, begins, status))));
                }
            }
            if self.child.is_none() && !is_held(&self.folder) {
                return Ok(None);
            }
            if let Some(at) = Starting::read(&self.folder) {
                say(if at.phase == "compacting" { Away::Compacting } else { Away::Importing });
                limit = WORKS.min(began.elapsed() + STARTS);
            }
            if began.elapsed() > limit {
                return Err(self.silent());
            }
            sleep(look).await;
            look = (look * 5 / 4).min(WELL / 2);
        }
    }

    /// Has a core end if no agent works there. One that has some at work, or is too old to know, stays: the window joins
    /// it, and the next one asks again. Its host may keep the agents for another core, but not for one that speaks to
    /// another kind of host, and nothing here says which kind that is.
    async fn gives_place(&mut self, core: &Record) -> Result<bool, Away> {
        self.replaced += 1;
        let way = format!("POST /shutdown-if-idle?pid={}", core.pid);
        let told = ask(&core.address(), &way, &core.token, AGREES).await;
        if !told.is_some_and(|(status, _)| status < 300) {
            return Ok(false);
        }
        let began = Instant::now();
        while is_held(&self.folder) || self.answers().await.is_some() {
            if began.elapsed() > ENDS {
                return Err(self.silent());
            }
            sleep(LOOK).await;
        }
        Ok(true)
    }

    /// Whether the core still answers, which it may do however long it takes with one question.
    pub async fn is_well(&self) -> bool {
        let Some(record) = Record::read(&self.folder) else { return false };
        ask(&record.address(), "GET /health", &record.token, SETTLES).await.is_some()
    }

    /// What to say of one that does not.
    pub fn is_silent(&self) -> Away {
        self.silent()
    }

    /// Ends the core that this window started, if it still says nothing. Its agents have a process of their own.
    pub async fn kill(&mut self) {
        if self.is_well().await {
            return;
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
            let _ = timeout(DIES, child.wait()).await;
        }
    }
}
