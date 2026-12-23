//! The scripts of an agent, each in a page of its own that nobody sees.

use super::{failed, profiles};
use crate::{
    App,
    error::{Result, refuse},
};
use api::{ThreadId, browser::Script};
use serde_json::{Value, json};
use std::time::Duration;

/// How long a script is listened to before the command line asks again.
const LISTENS: Duration = Duration::from_secs(20);

/// Runs a script of the agent in a page of its own, which reaches nothing but what it is answered. The command line
/// brings what the script needs, performs what it asks, and asks what comes next until it is over.
pub async fn run(app: &'static App, thread: ThreadId, Script { start, answers }: Script) -> Result<Value> {
    if let Some(start) = start {
        let page = app.chrome(&profiles::default(app)?).await?.open().await.map_err(failed)?;
        let before = app.browsers.of.lock().entry(thread).or_default().script.replace(page.clone());
        if let Some(before) = before {
            before.close().await;
        }
        page.evaluate::<Value>(&start).await.map_err(failed)?;
    }
    let page = app.browsers.of.lock().get(&thread).and_then(|of| of.script.clone());
    let Some(page) = page else { refuse!("No script runs in this conversation.") };
    let next = format!("next({}, {})", json!(answers), LISTENS.as_millis());
    let next: Value = page.evaluate(&next).await.map_err(failed)?;
    if next["over"] == true {
        if let Some(of) = app.browsers.of.lock().get_mut(&thread) {
            of.script = None;
        }
        page.close().await;
    }
    Ok(next)
}
