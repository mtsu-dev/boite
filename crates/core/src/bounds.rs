//! What agents may not do to the machine that a person works on.
//!
//! The host sees to it where its system lets it, which is Windows: another program can have its windows sent back, its
//! sound taken, and its share of the processors and of the memory limited. What comes of that is told here to who looks
//! at the conversation. On every system the [guard of the memory](crate::memory) looks as well.

use crate::{
    App,
    error::{Result, log},
    logs::story,
    memory,
    settings::settings,
    store::Tx,
    turns::Run,
};
use api::{
    ThreadId, Time, TurnId,
    logs::Level,
    settings::Settings,
    trace::{FocusPushed, Muted},
};
use host::{Bounds, News};
use serde_json::json;
use std::time::Duration;
use tokio::time::sleep;

/// How long what an agent left running may stay after its turn: the next one often follows, and may need it.
const REST: Duration = Duration::from_secs(10);

/// The settings are these now.
pub fn chosen(app: &App, settings: &Settings) {
    let [each, all] = memory::walls(settings);
    let busy = Some(settings.agent_cpu_cap_percent.0 as u8).filter(|percent| (1..100).contains(percent));
    app.host.bound(Bounds { behind: settings.focus_guard, silent: settings.mute_agents, busy, each, all });
}

pub fn start(app: &'static App) -> Result<()> {
    chosen(app, &app.read(|view| settings(view))?);
    let mut notes = app.host.notes();
    host::task::spawn(async move {
        while let Some(news) = notes.recv().await {
            if let Err(error) = tell(app, news) {
                log!("what an agent did to this machine is not told: {error:?}");
            }
        }
    });
    Ok(())
}

fn tell(app: &'static App, news: News) -> Result<()> {
    let thread = |whose: &str| whose.parse::<ThreadId>().map_err(anyhow::Error::msg);
    match news {
        News::Pushed { whose, pid, title, restored } => {
            let thread_id = thread(&whose)?;
            let message = format!("a window of pid {pid} was pushed back; restored={restored}");
            story::news(thread_id, Level::Info, ("process", "process.focus-pushed"), message, json!({}));
            app.hub.lock().emit(&FocusPushed { thread_id, pid, title, restored, at: Time::now() });
        }
        News::Muted { whose, pid } => {
            let thread_id = thread(&whose)?;
            let message = format!("the audio of pid {pid} is muted");
            story::news(thread_id, Level::Info, ("process", "process.muted"), message, json!({}));
            app.hub.lock().emit(&Muted { thread_id, pid, at: Time::now() });
        }
        News::Refused { whose, all } => memory::refused(app, thread(&whose)?, all)?,
        News::Tidied { whose, pid, program } => {
            let name = program.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or("unknown");
            log!("{whose}: pid {pid} ({name}) was left running with no parent and was stopped");
        }
        News::Note { text } => log!("agents are not held to all their bounds: {text}"),
        _ => {}
    }
    Ok(())
}

/// A turn is over. What it left running with nobody above it goes too, unless another turn began.
pub fn rested(tx: &mut Tx, thread: ThreadId, turn: TurnId) {
    tx.then(move |app| {
        host::task::spawn(async move {
            sleep(REST).await;
            let idle = app.read(|view| {
                let last = "SELECT id FROM turns WHERE thread = ?1 ORDER BY queued DESC, rowid DESC LIMIT 1";
                let is_last = view.one::<TurnId>(last, [thread])? == Some(turn);
                let run = view.find::<Run>(thread)?.filter(|run| is_last && run.turn.is_none());
                Ok(run.filter(|_| settings(view).is_ok_and(|settings| settings.reap_orphans)))
            });
            if let Ok(Some(run)) = idle {
                app.host.tidy(run.child);
            }
        });
    });
}
