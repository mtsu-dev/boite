//! The scripts of an agent, each in a page of its own that nobody sees.

use super::{failed, profiles};
use crate::{
    App,
    error::{Result, refuse},
    hub::ClientId,
    token,
};
use ::browser::Room;
use api::{ThreadId, browser};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// How long a script is listened to before the command line asks again.
const LISTENS: Duration = Duration::from_secs(20);

/// One that runs in a conversation.
pub struct Script {
    page: Arc<Room>,
    profile: String,
    /// The tab of its last step, by its name.
    pub tab: Option<String>,
}

impl Script {
    /// Whether it needs the browser of a profile.
    pub fn is_in(&self, profile: &str) -> bool {
        self.profile == profile
    }

    /// Whether it goes on in this tab.
    pub fn is_at(&self, tab: &str) -> bool {
        self.tab.as_deref() == Some(tab)
    }
}

/// Runs a script of the agent in a page of its own, which has no sign-in of any profile. The command line brings what
/// the script needs, performs what it asks, and asks what comes next until it is over.
pub async fn run(app: &'static App, client: ClientId, thread: ThreadId, asked: browser::Script) -> Result<Value> {
    let browser::Script { id, start, answers } = asked;
    let id = match start {
        Some(start) => begin(app, client, thread, &start).await?,
        None => id.unwrap_or_default(),
    };
    let page = app.browsers.of.lock().get(&thread).and_then(|of| of.scripts.get(&id)).map(|script| script.page.clone());
    let Some(page) = page else { refuse!("This script does not run any more in this conversation. Start it again.") };
    let next = format!("next({}, {})", json!(answers), LISTENS.as_millis());
    let mut next: Value = page.evaluate(&next).await.map_err(failed)?;
    if next["over"] == true
        && let Some(of) = app.browsers.of.lock().get_mut(&thread)
    {
        // Its command line tells of the page that it leaves.
        let tab = of.scripts.remove(&id).and_then(|script| script.tab);
        next["tab"] = json!(tab.filter(|tab| of.tabs.iter().any(|held| held.name == *tab)));
    }
    next["id"] = id.into();
    Ok(next)
}

/// Gives a script its page, and the id it goes by. Both go with the command line that runs it.
async fn begin(app: &'static App, client: ClientId, thread: ThreadId, start: &str) -> Result<String> {
    let profile = profiles::default(app)?;
    let page = Arc::new(app.chrome(&profile).await?.room().await.map_err(failed)?);
    let id = token::id::<12>("");
    let script = Script { page: page.clone(), profile, tab: None };
    app.browsers.of.lock().entry(thread).or_default().scripts.insert(id.clone(), script);
    let (left, script) = (app.hub.lock().departure(client), id.clone());
    host::task::spawn(async move {
        left.await;
        app.browsers.of.lock().get_mut(&thread).map(|of| of.scripts.remove(&script));
    });
    page.evaluate::<Value>(start).await.map_err(failed)?;
    Ok(id)
}
