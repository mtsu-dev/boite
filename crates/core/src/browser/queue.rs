//! One command at a time in each conversation. A page can hold one for good: each step of a command has its end, after
//! which the next command has its turn and the work of this one goes on where nobody waits for it.

use super::{commands, tabs::Held};
use crate::{
    App,
    error::{Result, refuse},
    hub::ClientId,
    logs::story,
};
use api::{
    ThreadId, Time,
    browser::{Action, Blocking, Reply, Step, Stuck},
    logs::Level,
};
use parking_lot::Mutex;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::Notify,
    time::{Instant, sleep_until},
};

/// A command while it runs.
pub struct Running {
    action: String,
    since: Time,
    now: Mutex<Now>,
    moved: Notify,
}

struct Now {
    step: Step,
    since: Time,
    until: Instant,
    /// The tab it is for, and whether it acts in it already.
    tab: Option<String>,
    acts: bool,
    given_up: bool,
}

impl Running {
    fn new(action: &Action, tab: Option<String>) -> Self {
        let (action, now) = (action.kind(), Time::now());
        let until = Instant::now() + patience(&action, Step::Act);
        let step = Now { step: Step::Act, since: now, until, tab, acts: false, given_up: false };
        Self { action, since: now, now: step.into(), moved: Notify::new() }
    }

    /// Begins a step. The late work of a command that was given up goes no further.
    pub fn enter(&self, step: Step) -> Result<()> {
        let mut now = self.now.lock();
        if now.given_up {
            refuse!("browser {} was given up at its {} step; its late work stops here", self.action, said(now.step));
        }
        (now.step, now.since, now.until) = (step, Time::now(), Instant::now() + patience(&self.action, step));
        self.moved.notify_one();
        Ok(())
    }

    /// It is about this tab from now on.
    pub fn is_for(&self, held: &Held) {
        self.now.lock().tab = Some(held.name.clone());
    }

    /// It acts in its tab from now on.
    pub fn acts(&self) -> Result<()> {
        self.enter(Step::Act)?;
        self.now.lock().acts = true;
        Ok(())
    }

    pub fn told(&self) -> Blocking {
        let now = self.now.lock();
        Blocking {
            action: self.action.clone(),
            tab_id: now.tab.clone(),
            step: now.step,
            started_at: self.since.0,
            step_started_at: now.since.0,
        }
    }

    /// Returns once a step took too long.
    async fn stalls(&self) {
        loop {
            let until = self.now.lock().until;
            tokio::select! {
                () = self.moved.notified() => {}
                () = sleep_until(until) => return,
            }
        }
    }
}

fn said(step: Step) -> &'static str {
    match step {
        Step::Start => "start",
        Step::Attach => "attach",
        Step::Wake => "wake",
        Step::Act => "act",
    }
}

/// How long a step may take: a browser that starts reads its sign-ins too, and a page has its own time to load.
fn patience(action: &str, step: Step) -> Duration {
    Duration::from_secs(match step {
        Step::Start => 90,
        Step::Attach => 60,
        Step::Wake => 30,
        // Its encoder has a whole video to finish.
        Step::Act if action.starts_with("recording-") => 110,
        Step::Act => 60,
    })
}

/// Runs a command once those before it are done.
pub async fn run(
    app: &'static App,
    client: ClientId,
    thread: ThreadId,
    tab: Option<String>,
    action: Action,
) -> Result<Reply> {
    let turn = app.browsers.of.lock().entry(thread).or_default().turn.clone();
    let _turn = turn.lock_owned().await;
    if !app.hub.lock().knows(client) {
        refuse!("whoever asked for this browser {} left before its turn", action.kind());
    }
    let running = Arc::new(Running::new(&action, tab.clone()));
    app.browsers.of.lock().entry(thread).or_default().running = Some(running.clone());
    let mut work = {
        let running = running.clone();
        tokio::spawn(async move { commands::run(app, thread, tab.as_deref(), action, &running).await })
    };
    let done = tokio::select! {
        done = &mut work => Some(done),
        () = running.stalls() => None,
    };
    if let Some(of) = app.browsers.of.lock().get_mut(&thread) {
        of.running = None;
    }
    if let Some(done) = done {
        return done?;
    }
    let (told, held) = {
        let mut now = running.now.lock();
        now.given_up = true;
        (Now { tab: now.tab.clone(), ..*now }, now.tab.clone().filter(|_| now.acts))
    };
    let (action, step, now) = (&running.action, said(told.step), Time::now());
    let on = told.tab.map(|tab| format!(" on tab {tab}")).unwrap_or_default();
    let message = format!(
        "Browser {action} of thread {thread}{on} stalled at its {step} step for {} ms, {} ms after it started; its \
         queue moved on",
        (now - told.since).as_millis(),
        (now - running.since).as_millis()
    );
    story::about(thread, Level::Warn, ("browser", "browser.command-stalled"), message, Value::Null);
    if let Some(tab) = held {
        // It may still change its page: until it ends, nothing else is done there.
        app.browsers.edit(thread, &tab, |held| held.stuck = Some(Stuck { action: action.clone(), since: now.0 }));
        app.tabs_changed(thread, false);
        tokio::spawn(async move {
            let _ = work.await;
            app.browsers.edit(thread, &tab, |held| held.stuck = None);
            app.tabs_changed(thread, false);
        });
    }
    let took = patience(action, told.step).as_secs();
    refuse!(
        "browser {action} gave up after its {step} step took {took} s; the conversation's next browser command runs now"
    )
}
