//! An agent that starts while the first message for it is still being written, so that it is there to read it.
//!
//! It is told nothing but what every agent is told as it begins, and no conversation has it yet: a core that is cut off
//! leaves it to the next one, which ends it.

use super::{agent::token_of, outfit};
use crate::{
    App, agent,
    error::{Result, log},
    memory, processes,
    providers::updates,
    settings::settings,
    store::Db,
    turns::execution,
};
use agents::{Codec, Env, Out, Protocol, Session, TOKEN};
use api::{ThreadId, threads::Thread};
use host::{Child, ChildId, Host, Output, Spec};
use std::{mem::take, time::Duration};
use tokio::time::timeout;

/// How long one that nobody needs has to end by itself.
const GRACE: Duration = Duration::from_millis(500);
/// How long its end is waited for before the folder it is in goes.
const END: Duration = Duration::from_secs(3);

/// What a process is started with. The settings that chose it say whether another one would be the same.
type Wanted = (Protocol, Session, Env);

/// An agent as it begins.
pub struct Begun {
    pub id: ChildId,
    /// Its process, or what to start.
    pub child: Result<Child, Spec>,
    /// Its program, and all it is started with.
    pub program: (String, String),
    pub codec: Box<dyn Codec>,
    pub out: Out,
    /// What it was told already, and what it said since.
    pub told: String,
    pub said: Vec<Output>,
}

impl Begun {
    pub fn new(app: &App, db: &Db, thread: ThreadId, (protocol, session, env): &Wanted) -> Result<Self> {
        let mut out = Out::default();
        let codec = protocol.open(session, &mut out);
        let launch = protocol.launch(session);
        let id = Host::new_child()?;
        let spec = Spec {
            program: launch.program,
            args: launch.args,
            env: agent::env(app, thread, &token_of(app, id), [launch.env, env.clone()].concat())?,
            cwd: session.cwd.clone(),
            memory: memory::quota(&settings(db)?),
            ..Spec::default()
        };
        let line = [std::slice::from_ref(&spec.program), &spec.args].concat().join(" ");
        let program = (spec.program.clone(), line);
        Ok(Self { id, child: Err(spec), program, codec, out, told: String::new(), said: vec![] })
    }

    /// Whether its process is still there. What it said until now is kept for who reads it.
    fn lives(&mut self) -> bool {
        let Ok(child) = &mut self.child else { return false };
        self.said.extend(std::iter::from_fn(|| child.try_next()));
        !self.said.iter().any(is_over)
    }

    fn pid(&self) -> Option<u32> {
        self.said.iter().find_map(|said| if let Output::Started { pid } = said { Some(*pid) } else { None })
    }
}

pub struct Warm {
    wanted: Wanted,
    pub begun: Begun,
}

impl Warm {
    /// Whether it is what a prompt wants its agent to be.
    pub fn serves(&mut self, wanted: &Wanted) -> bool {
        self.wanted == *wanted && self.begun.lives()
    }

    /// Ends one that nobody needs.
    pub async fn discard(self) {
        let Ok(mut child) = self.begun.child else { return };
        child.kill(GRACE);
        let _ = timeout(END, async { while !is_over(&child.next().await) {} }).await;
        child.forget();
    }
}

fn is_over(output: &Output) -> bool {
    matches!(output, Output::Exited(_) | Output::Lost(_))
}

/// Starts the agent of a conversation that is not there yet, if it can do without this core for now.
pub fn start(app: &'static App, thread: &Thread) -> Result<()> {
    let begun = app.read(|view| {
        let runs = app.providers.get(&thread.provider_id)?.runnable().is_ok();
        if !runs || updates::is_held(app, &thread.provider_id) {
            return Ok(None);
        }
        let wanted = outfit(app, view, thread.clone(), execution(thread), (None, None))?;
        // It would ask this core for its tools at once, which knows no such agent.
        if !wanted.1.servers.is_empty() {
            return Ok(None);
        }
        Ok(Some((Begun::new(app, view, thread.id, &wanted)?, wanted)))
    })?;
    let Some((mut begun, wanted)) = begun else { return Ok(()) };
    if let Err(spec) = begun.child {
        let mut child = app.host.spawn(begun.id, spec);
        begun.told = take(&mut begun.out.stdin);
        child.write(begun.told.replace(TOKEN, &token_of(app, begun.id)));
        begun.child = Ok(child);
    }
    app.warm.lock().insert(thread.id, Warm { wanted, begun });
    Ok(())
}

pub fn take_one(app: &App, thread: ThreadId) -> Option<Warm> {
    app.warm.lock().remove(&thread)
}

/// Writes down the process of one for somebody who asks what runs: until a conversation has it, nobody listens to it.
pub fn note(app: &'static App, thread: ThreadId) -> Result<()> {
    let known = app.warm.lock().get_mut(&thread).and_then(|Warm { begun, .. }| {
        begun.lives();
        Some((begun.pid()?, begun.program.clone()))
    });
    let Some((pid, (program, line))) = known else { return Ok(()) };
    app.write(|tx| processes::begin(tx, thread, pid, program, line))
}

/// There will be no such conversation, or it wants another agent.
pub async fn discard(app: &'static App, thread: ThreadId) {
    let Some(warm) = take_one(app, thread) else { return };
    let pid = warm.begun.pid();
    warm.discard().await;
    if let Some(Err(error)) = pid.map(|pid| app.write(|tx| processes::gone(tx, thread, pid))) {
        log!("{thread}: {error:?}");
    }
}
