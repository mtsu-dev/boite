//! The scripts of an agent, each in a page of its own that nobody sees.

use super::{failed, profiles};
use crate::{
    App,
    error::{Result, refuse},
    token,
};
use ::browser::Room;
use api::{ThreadId, browser};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a script is listened to before the command line asks again.
const LISTENS: Duration = Duration::from_secs(20);
/// Its command line was killed when nobody asked for that long, which is more than any step takes.
const GIVEN_UP: Duration = Duration::from_secs(15 * 60);

/// One that runs in a conversation.
pub struct Script {
    page: Arc<Room>,
    profile: String,
    asked: Instant,
}

impl Script {
    /// Whether it needs the browser of a profile.
    pub fn is_in(&self, profile: &str) -> bool {
        self.profile == profile && self.is_awaited()
    }

    fn is_awaited(&self) -> bool {
        self.asked.elapsed() < GIVEN_UP
    }
}

/// Runs a script of the agent in a page of its own, which has no sign-in of any profile. The command line brings what
/// the script needs, performs what it asks, and asks what comes next until it is over.
pub async fn run(app: &'static App, thread: ThreadId, asked: browser::Script) -> Result<Value> {
    let browser::Script { id, start, answers } = asked;
    let id = match start {
        Some(start) => begin(app, thread, &start).await?,
        None => id.unwrap_or_default(),
    };
    let page = app.browsers.of.lock().get_mut(&thread).and_then(|of| of.scripts.get_mut(&id)).map(|script| {
        script.asked = Instant::now();
        script.page.clone()
    });
    let Some(page) = page else { refuse!("This script does not run any more in this conversation. Start it again.") };
    let next = format!("next({}, {})", json!(answers), LISTENS.as_millis());
    let mut next: Value = page.evaluate(&next).await.map_err(failed)?;
    if next["over"] == true
        && let Some(of) = app.browsers.of.lock().get_mut(&thread)
    {
        of.scripts.remove(&id);
    }
    next["id"] = id.into();
    Ok(next)
}

/// Gives a script its page, and the id it goes by.
async fn begin(app: &'static App, thread: ThreadId, start: &str) -> Result<String> {
    let profile = profiles::default(app)?;
    let page = Arc::new(app.chrome(&profile).await?.room().await.map_err(failed)?);
    let id = token::id::<12>("");
    let script = Script { page: page.clone(), profile, asked: Instant::now() };
    {
        let mut of = app.browsers.of.lock();
        let scripts = &mut of.entry(thread).or_default().scripts;
        scripts.retain(|_, script| script.is_awaited());
        scripts.insert(id.clone(), script);
    }
    page.evaluate::<Value>(start).await.map_err(failed)?;
    Ok(id)
}
