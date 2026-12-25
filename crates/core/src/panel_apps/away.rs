//! The pages of a conversation that was deleted, or left with its project, while it can still come back. Their rows go
//! with that of the conversation, so all of them wait in a document, which is erased with what was said there.

use super::tell;
use crate::{
    error::Result,
    store::{Document, Tx},
};
use api::{PanelAppId, ThreadId, panel_apps::Change};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Away {
    /// What the columns of each hold: the app, its state and its sources.
    apps: Vec<(PanelAppId, String, String, String)>,
    pages: Vec<(PanelAppId, u32, String)>,
}

impl Document for Away {
    const NAME: &'static str = "panel-apps";
    type Id = ThreadId;
}

impl Away {
    /// Another conversation of the project may show one that is pinned.
    fn tell(&self, tx: &mut Tx, change: Change) -> Result<()> {
        for (_, data, ..) in &self.apps {
            tell(tx, &serde_json::from_str(data)?, change);
        }
        Ok(())
    }
}

/// Before its row goes.
pub fn put_away(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let apps = "SELECT id, data, state, sources FROM panel_apps WHERE thread = ?1 ORDER BY rowid";
    let apps = tx.all(apps, [thread], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
    if apps.is_empty() {
        return Ok(());
    }
    let pages = "SELECT app, version, html FROM panel_pages JOIN panel_apps ON id = app WHERE thread = ?1";
    let pages = tx.all(pages, [thread], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    let away = Away { apps, pages };
    away.tell(tx, Change::Remove)?;
    away.put(tx, thread)
}

/// Once its row is back.
pub fn bring_back(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let away = Away::of(tx, thread)?;
    if away.apps.is_empty() {
        return Ok(());
    }
    away.tell(tx, Change::Update)?;
    // What they show is read again from now on.
    tx.then(|app| app.panel_apps.ring());
    let Away { apps, pages } = away;
    for (id, data, state, sources) in apps {
        let sql = "INSERT INTO panel_apps (id, thread, data, state, sources) VALUES (?1, ?2, ?3, ?4, ?5)";
        tx.execute(sql, (id, thread, data, state, sources))?;
    }
    for page in pages {
        tx.execute("INSERT INTO panel_pages (app, version, html) VALUES (?1, ?2, ?3)", page)?;
    }
    Away::forget(tx, thread)
}
