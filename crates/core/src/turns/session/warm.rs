//! An agent that starts while the first message for it is still being written, so that it is there to read it.
//!
//! It is told nothing but what every agent is told as it begins, and [answered](Begun::hear) until it only waits for a
//! prompt. No conversation has it yet: a core that is cut off leaves it to the next one, which ends it.

use super::outfit;
use crate::{
    App,
    agent::{self, door},
    error::{Result, log},
    memory, processes,
    providers::updates,
    settings::settings,
    store::Tx,
    turns::execution,
};
use agents::{Codec, Env, Out, Protocol, Session, TOKEN};
use api::{ThreadId, threads::Thread};
use bytes::BytesMut;
use host::{Child, ChildId, Host, Output, Spec};
use std::{
    future::poll_fn,
    mem::take,
    pin::pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{task::AbortHandle, time::timeout};

/// How long one that nobody needs has to end by itself.
const GRACE: Duration = Duration::from_millis(500);
/// How long its end is waited for before the folder it is in goes.
const END: Duration = Duration::from_secs(3);

/// What a process is started with. The settings that chose it say whether another one would be the same.
type Wanted = (Protocol, Session, Env);

/// An agent as it begins.
pub struct Begun {
    pub id: ChildId,
    /// What it speaks to this core with.
    pub token: String,
    /// Its process, or what to start.
    pub child: Result<Child, Spec>,
    /// Its program, and all it is started with.
    pub program: (String, String),
    pub codec: Box<dyn Codec>,
    /// What came of it that only a conversation can have, and what it is not told yet.
    pub out: Out,
    /// What it was told already.
    pub told: String,
    /// How much of what it wrote the codec had, and the line it is in the middle of.
    pub read: u64,
    pub line: BytesMut,
    /// The rest that it said: that it started, its complaints, its end.
    pub said: Vec<Output>,
}

impl Begun {
    pub fn new(app: &App, tx: &mut Tx, thread: ThreadId, (protocol, session, env): &Wanted) -> Result<Self> {
        let mut out = Out::default();
        let codec = protocol.open(session, &mut out);
        let launch = protocol.launch(session);
        let (id, token) = (Host::new_child()?, door::open(tx, thread)?);
        let spec = Spec {
            program: launch.program,
            args: launch.args,
            env: agent::env(app, thread, &token, [launch.env, env.clone()].concat())?,
            cwd: session.cwd.clone(),
            memory: memory::quota(&settings(tx)?),
            ..Spec::default()
        };
        let line = [std::slice::from_ref(&spec.program), &spec.args].concat().join(" ");
        let program = (spec.program.clone(), line);
        Ok(Self {
            id,
            token,
            child: Err(spec),
            program,
            codec,
            out,
            told: String::new(),
            read: 0,
            line: BytesMut::new(),
            said: vec![],
        })
    }

    /// Has the codec read what it says and answer it, as it would in a conversation: its session is open before the
    /// first prompt is there.
    fn hear(&mut self, app: &App, said: Output) {
        let Output::Wrote { bytes, .. } = said else { return self.said.push(said) };
        self.line.extend_from_slice(&bytes);
        let Some(end) = self.line.iter().rposition(|byte| *byte == b'\n') else { return };
        let lines = self.line.split_to(end + 1).freeze();
        for line in lines.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            self.codec.line(&app.secrets.known.over(&String::from_utf8_lossy(line)), &mut self.out);
        }
        self.read += lines.len() as u64;
        self.tell();
    }

    fn tell(&mut self) {
        let words = take(&mut self.out.stdin);
        if let Ok(child) = &mut self.child
            && !words.is_empty()
        {
            child.write(words.replace(TOKEN, &self.token));
            self.told += &words;
        }
    }

    /// Whether its process is still there.
    fn lives(&mut self, app: &App) -> bool {
        while let Ok(child) = &mut self.child
            && let Some(said) = child.try_next()
        {
            self.hear(app, said);
        }
        self.child.is_ok() && !self.said.iter().any(is_over)
    }

    fn pid(&self) -> Option<u32> {
        self.said.iter().find_map(|said| if let Output::Started { pid } = said { Some(*pid) } else { None })
    }
}

pub struct Warm {
    wanted: Wanted,
    pub begun: Begun,
    _ear: Ear,
}

/// Who listens to it until a conversation does.
struct Ear(AbortHandle);

impl Drop for Ear {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Ear {
    fn new(app: &'static App, thread: ThreadId) -> Self {
        let hear = move |cx: &mut Context| {
            let mut warm = app.warm.lock();
            // Somebody has it now.
            let Some(Warm { begun, .. }) = warm.get_mut(&thread) else { return Poll::Ready(()) };
            loop {
                let Ok(child) = &mut begun.child else { return Poll::Ready(()) };
                let Poll::Ready(said) = pin!(child.next()).poll(cx) else { return Poll::Pending };
                let is_over = is_over(&said);
                begun.hear(app, said);
                if is_over {
                    return Poll::Ready(());
                }
            }
        };
        Self(tokio::spawn(poll_fn(hear)).abort_handle())
    }
}

impl Warm {
    /// Whether it is what a prompt wants its agent to be.
    pub fn serves(&mut self, app: &App, wanted: &Wanted) -> bool {
        self.wanted == *wanted && self.begun.lives(app)
    }

    /// Ends one that nobody needs.
    pub async fn discard(self) {
        let Ok(mut child) = self.begun.child else { return };
        if !self.begun.said.iter().any(is_over) {
            child.kill(GRACE);
            let _ = timeout(END, async { while !is_over(&child.next().await) {} }).await;
        }
        child.forget();
    }
}

fn is_over(output: &Output) -> bool {
    matches!(output, Output::Exited(_) | Output::Lost(_))
}

/// Starts the agent of a conversation that is not there yet, if it can do without this core for now.
pub fn start(app: &'static App, thread: &Thread) -> Result<()> {
    let begun = app.write(|tx| {
        let runs = app.providers.get(&thread.provider_id)?.runnable().is_ok();
        if !runs || updates::is_held(app, &thread.provider_id) {
            return Ok(None);
        }
        let wanted = outfit(app, tx, thread.clone(), execution(thread), (None, None))?;
        // It would ask this core for its tools at once, which knows no such agent.
        if !wanted.1.servers.is_empty() {
            return Ok(None);
        }
        Ok(Some((Begun::new(app, tx, thread.id, &wanted)?, wanted)))
    })?;
    let Some((mut begun, wanted)) = begun else { return Ok(()) };
    if let Err(spec) = begun.child {
        begun.child = Ok(app.host.spawn(begun.id, spec));
        begun.tell();
    }
    let mut warm = app.warm.lock();
    warm.insert(thread.id, Warm { wanted, begun, _ear: Ear::new(app, thread.id) });
    Ok(())
}

pub fn take_one(app: &App, thread: ThreadId) -> Option<Warm> {
    app.warm.lock().remove(&thread)
}

/// Writes down the process of one for somebody who asks what runs: until a conversation has it, nobody listens to it.
pub fn note(app: &'static App, thread: ThreadId) -> Result<()> {
    let known = app.warm.lock().get_mut(&thread).and_then(|Warm { begun, .. }| {
        begun.lives(app);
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
    let gone = app.write(|tx| {
        // Without its conversation, nobody has a token to speak with.
        if tx.find::<Thread>(thread)?.is_none() {
            door::close(tx, thread)?;
        }
        pid.map_or(Ok(()), |pid| processes::gone(tx, thread, pid))
    });
    if let Err(error) = gone {
        log!("{thread}: {error:?}");
    }
}
