//! The test of a server: it is started or reached as an agent would, greeted, asked for its tools, and left.

use super::{
    kept::{Kept, keep},
    link::{Ear, Link, Target, Trouble, VERSIONS},
    session::greeting,
};
use crate::{App, error::Result, policy, router::Ctx, store::Document, words::start};
use api::{
    ById,
    mcp::{Failure, Probe, Server, Tool},
    policy::Rule,
    projects::Project,
};
use serde_json::Value;
use std::{env, fs, path::PathBuf, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout};

/// What a test has to show for itself in this time.
const TEST: Duration = Duration::from_secs(12);
/// The most tools it shows, and the longest reason why there are none.
const TOOLS: usize = 250;
const REASON: usize = 700;

/// An empty folder of its own, for a server of every project: none of them is its place.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // What its program still holds stays for the system to clear.
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub async fn test(Ctx { app, .. }: Ctx, ById { id }: ById) -> Result<Probe> {
    policy::check(Rule::Mcp)?;
    let (server, edition, folder) = app.read(|view| {
        let server = super::installed(view, &id)?;
        let project = server.project_ids.first().map(|project| view.get::<Project>(*project)).transpose()?;
        Ok((server, Kept::of(view, id)?.edition, project.map(|project| project.path)))
    })?;
    let started = Instant::now();
    let mut cuts = app.mcp.cuts.subscribe();
    let tried = tokio::select! {
        tried = timeout(TEST, attempt(app, &server, folder)) => tried.unwrap_or_else(|_| {
            Err(Trouble::silent("The MCP server did not answer before the test deadline"))
        }),
        () = async { while !policy::forbids(Rule::Mcp) { let _ = cuts.changed().await; } } => Err(Trouble::cut()),
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    if let Err(refusal) = policy::check(Rule::Mcp) {
        return Ok(Probe { latency_ms, error: Some(refusal.problem().message), ..Probe::default() });
    }
    let (about, tools) = match tried {
        Ok(tried) => tried,
        Err(trouble) => {
            let error = Some(start(&text(&trouble), REASON));
            let (failure, status) = match trouble {
                Trouble::Gone { .. } => (Some(Failure::Exited), None),
                Trouble::Failed { why, status, .. } => (why, status),
                Trouble::Said(_) => (None, None),
            };
            return Ok(Probe { latency_ms, error, failure, status, ..Probe::default() });
        }
    };
    keep(app, &server.id, edition, |kept| {
        (kept.about, kept.asked) = (Some(about.clone()), Some(VERSIONS[0].into()));
        kept.lists.insert("tools/list".into(), tools.clone());
    })?;
    let said = |name: &str| about["serverInfo"][name].as_str().map(str::to_string);
    let (server_name, server_version) = (said("name"), said("version"));
    let tools = tools.iter().take(TOOLS).filter_map(tool).collect();
    Ok(Probe { ok: true, latency_ms, server_name, server_version, tools, ..Probe::default() })
}

async fn attempt(
    app: &'static App,
    server: &Server,
    folder: Option<String>,
) -> std::result::Result<(Value, Vec<Value>), Trouble> {
    let own = Folder(env::temp_dir().join(crate::token::id::<32>("boite-mcp-probe-")));
    let folder = match folder {
        Some(folder) => folder,
        None => {
            fs::create_dir(&own.0).map_err(|error| Trouble::new(Failure::Exited, error.to_string()))?;
            own.0.to_string_lossy().into()
        }
    };
    let ear: Ear = Arc::new(|message| super::session::deaf(&message));
    let to = Target {
        server,
        own: app.mcp.safe.of(&server.id),
        folder: &folder,
        grace: Duration::ZERO,
        env: None,
        agent: None,
    };
    let link = Link::open(app, to, greeting(VERSIONS[0]), ear).await?;
    let tools = link.all("tools/list", "tools").await?;
    Ok((link.about.clone(), tools))
}

fn text(trouble: &Trouble) -> String {
    let Trouble::Gone { last, is_whole } = trouble else { return trouble.text() };
    let last = if *is_whole && !last.is_empty() { format!(": {last}") } else { String::new() };
    format!("The MCP server process exited before answering{last}")
}

/// A tool in a list that says no more than its name.
pub fn brief(listed: &Value) -> Option<Tool> {
    Some(Tool { description: None, ..tool(listed)? })
}

fn tool(listed: &Value) -> Option<Tool> {
    let text = |field: &str| listed[field].as_str().map(str::to_string);
    let read_only = listed["annotations"]["readOnlyHint"] == true;
    Some(Tool { name: text("name")?, description: text("description"), read_only })
}
