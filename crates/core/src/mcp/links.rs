//! The servers at work, and what is known of those that are not: an agent that starts asks what each one can do, and
//! that wakes no program.

use super::link::{Answer, Heard, Link, Trouble};
use crate::{
    App,
    error::{Error, Result as Told, log},
    shared::Shared,
    store::Document,
};
use api::mcp::{Failure, Server, Way};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};
use tokio::time::timeout;

/// A first start may fetch the whole program.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Links {
    open: Mutex<HashMap<Place, Arc<Link>>>,
    opening: Shared<Place, Result<Arc<Link>, Trouble>>,
}

/// A server, the edition of it, and the folder its program runs in.
type Place = (String, u64, String);

/// The document about a server: what it said last. It goes with an edit.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Another one with each edit.
    pub edition: u64,
    pub about: Option<Value>,
    /// Everything it lists, by the method that asks for it.
    pub lists: BTreeMap<String, Vec<Value>>,
}

impl Document for Kept {
    const NAME: &str = "mcp";
    type Id = String;
}

/// What a list is called in the answer to its method.
pub fn field(method: &str) -> Option<&'static str> {
    Some(match method {
        "tools/list" => "tools",
        "prompts/list" => "prompts",
        "resources/list" => "resources",
        "resources/templates/list" => "resourceTemplates",
        _ => return None,
    })
}

pub fn kept(app: &'static App, id: &str) -> Told<Kept> {
    app.read(|view| Kept::of(view, id.into()))
}

/// Writes down what a server said, unless it was edited since.
pub fn keep(app: &'static App, id: &str, edition: u64, change: impl FnOnce(&mut Kept)) -> Told<()> {
    app.write(|tx| {
        let mut kept = Kept::of(tx, id.into())?;
        if kept.edition != edition {
            return Ok(());
        }
        change(&mut kept);
        kept.put(tx, id.into())
    })
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        if let Error::Internal(error) = &error {
            log!("mcp: {error:?}");
        }
        Self::new(Failure::Unreachable, error.problem().message)
    }
}

/// The server for whoever works in this folder. The first to need it starts it, and the others wait for that.
async fn link(app: &'static App, server: &Server, folder: &str) -> Result<Arc<Link>, Trouble> {
    let links = &app.mcp.links;
    let edition = kept(app, &server.id)?.edition;
    let folder = if matches!(server.way, Way::Stdio { .. }) { folder } else { "" };
    let place = (server.id.clone(), edition, folder.to_string());
    let opened = links.opening.get(place.clone(), async {
        if let Some(link) = links.open.lock().get(&place).filter(|link| !link.is_over()) {
            return Ok(Ok(link.clone()));
        }
        let own = app.mcp.safe.of(&server.id);
        let opened = timeout(PATIENCE, Box::pin(Link::open(app, server, own, folder))).await;
        let link = match opened.unwrap_or_else(|_| Err(Trouble::silent())) {
            Ok(link) => Arc::new(link),
            Err(trouble) => return Ok(Err(trouble)),
        };
        keep(app, &server.id, edition, |kept| kept.about = Some(link.about.clone()))?;
        let mut open = links.open.lock();
        open.retain(|_, link| !link.is_over());
        open.insert(place, link.clone());
        tokio::spawn(refresh(app, server.id.clone(), edition, link.clone()));
        Ok(Ok(link))
    });
    opened.await?
}

/// Reads again what is known of a server that runs: it may be another version of itself.
async fn refresh(app: &'static App, id: String, edition: u64, link: Arc<Link>) {
    let Ok(known) = kept(app, &id) else { return };
    for (method, before) in known.lists {
        if let Ok(now) = all(&link, &method).await
            && now != before
            && let Err(error) = keep(app, &id, edition, |kept| drop(kept.lists.insert(method, now)))
        {
            log!("mcp: {error:?}");
        }
    }
}

/// A server said something to everybody.
pub fn noticed(app: &'static App, id: &str, method: &str) {
    if !method.ends_with("/list_changed") {
        return;
    }
    for ((server, edition, _), link) in app.mcp.links.open.lock().iter().filter(|((server, ..), _)| server == id) {
        tokio::spawn(refresh(app, server.clone(), *edition, link.clone()));
    }
}

/// Ends a server wherever it runs.
pub fn close(app: &App, id: &str) {
    app.mcp.links.open.lock().extract_if(|(server, ..), _| server == id).for_each(|(_, link)| link.end());
}

pub async fn ask(
    app: &'static App,
    server: &Server,
    folder: &str,
    method: &str,
    params: Value,
    heard: Heard,
) -> Answer {
    let answer = link(app, server, folder).await?.ask(method, params.clone(), Some(heard.clone())).await;
    match answer {
        // It was started again since, and did nothing of this.
        Err(trouble) if trouble.is_forgotten() => {
            close(app, &server.id);
            link(app, server, folder).await?.ask(method, params, Some(heard)).await
        }
        answer => answer,
    }
}

/// What a server says of itself.
pub async fn about(app: &'static App, server: &Server, folder: &str) -> Answer {
    match kept(app, &server.id)?.about {
        Some(about) => Ok(about),
        None => Ok(link(app, server, folder).await?.about.clone()),
    }
}

/// Everything a server lists, from what is known of it if anything is.
pub async fn list(app: &'static App, server: &Server, folder: &str, method: &str) -> Result<Vec<Value>, Trouble> {
    let kept = kept(app, &server.id)?;
    if let Some(known) = kept.lists.get(method) {
        return Ok(known.clone());
    }
    let listed = all(&*link(app, server, folder).await?, method).await?;
    keep(app, &server.id, kept.edition, |kept| drop(kept.lists.insert(method.into(), listed.clone())))?;
    Ok(listed)
}

/// Every page of a list.
pub async fn all(link: &Link, method: &str) -> Result<Vec<Value>, Trouble> {
    let (mut all, mut params) = (vec![], json!({}));
    for _ in 0..100 {
        let mut page = link.ask(method, params, None).await?;
        if let Some(items) = page[field(method).unwrap_or_default()].as_array_mut() {
            all.append(items);
        }
        match page["nextCursor"].as_str() {
            Some(cursor) => params = json!({ "cursor": cursor }),
            None => break,
        }
    }
    Ok(all)
}
