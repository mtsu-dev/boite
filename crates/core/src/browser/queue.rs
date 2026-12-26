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
    /// The one that it is a step of.
    pub script: Option<String>,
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
    /// The profile that it opens a tab of.
    opens: Option<String>,
    given_up: bool,
}

impl Running {
    fn new(action: &Action, tab: Option<String>, script: Option<String>) -> Self {
        let (action, now) = (action.kind(), Time::now());
        let until = Instant::now() + patience(&action, Step::Act);
        let step = Now { step: Step::Act, since: now, until, tab, acts: false, opens: None, given_up: false };
        Self { action, script, since: now, now: step.into(), moved: Notify::new() }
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

    /// It opens a tab of this profile, whose browser stays for that.
    pub fn opens(&self, profile: &str) {
        self.now.lock().opens = Some(profile.into());
    }

    pub fn is_opening(&self, profile: &str) -> bool {
        self.now.lock().opens.as_deref() == Some(profile)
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

    /// Returns once a step took too long, and lets the work go no further.
    async fn stalls(&self) {
        loop {
            let until = self.now.lock().until;
            tokio::select! {
                () = self.moved.notified() => {}
                () = sleep_until(until) => {
                    let mut now = self.now.lock();
                    // It may have begun its next step this very moment.
                    if now.until == until {
                        now.given_up = true;
                        return;
                    }
                }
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
    (tab, script): (Option<String>, Option<String>),
    action: Action,
) -> Result<Reply> {
    let turn = app.browsers.of.lock().entry(thread).or_default().turn.clone();
    let _turn = turn.lock_owned().await;
    if !app.hub.lock().knows(client) {
        refuse!("whoever asked for this browser {} left before its turn", action.kind());
    }
    let running = Arc::new(Running::new(&action, tab.clone(), script));
    app.browsers.of.lock().entry(thread).or_default().running = Some(running.clone());
    let mut work = {
        let running = running.clone();
        host::task::spawn(async move { commands::run(app, thread, tab.as_deref(), action, &running).await })
    };
    let done = tokio::select! {
        biased;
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
        let now = running.now.lock();
        (Now { tab: now.tab.clone(), opens: None, ..*now }, now.tab.clone().filter(|_| now.acts))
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
        let page = app.browsers.held(thread, Some(&tab)).ok();
        host::task::spawn(async move {
            // Where a script of the page holds it, nothing of this ends before that one does.
            if let Some(held) = page {
                held.tab.lets_go().await;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use tokio::time::{sleep, timeout};

    #[tokio::test]
    async fn a_step_that_begins_as_the_last_one_was_to_end_has_its_own_time() {
        let moment = Duration::from_millis(5);
        for _ in 0..20 {
            let running = Running::new(&Action::Status, None, None);
            running.now.lock().until = Instant::now() + moment;
            let mut stalls = pin!(running.stalls());
            if timeout(Duration::ZERO, &mut stalls).await.is_ok() {
                // The machine was slower than this moment is long.
                continue;
            }
            sleep(3 * moment).await;
            running.enter(Step::Wake).unwrap();
            assert!(timeout(moment, stalls).await.is_err());
            running.enter(Step::Act).unwrap();
        }
    }
}
