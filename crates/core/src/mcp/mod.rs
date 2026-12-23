//! MCP servers: a person sets one up once, and every agent has its tools, through one process or one session for all.
//!
//! A server is a row, and what opens it is in a [file](safe) apart. An agent is given an address of this core for each
//! server that [reaches] its conversation, and its own token opens them: the [door] answers there with what is
//! [known](links) of the server, or asks it over the one [link] there is. Whether an agent may have it is read from the
//! row at every call, so whatever changes counts at once.

mod check;
mod discover;
pub mod door;
pub mod gmail;
pub mod link;
mod links;
mod oauth;
pub mod safe;
mod schema;
mod search;
pub mod signin;
mod tokens;

use crate::{
    App,
    error::{Error, Result, log},
    mochis::{self, Mochi},
    policy,
    router::{Ctx, Routes},
    secrets::check_link,
    shared::Shared,
    store::{Db, Document, Row, Tx},
};
use api::{
    ById, MochiId, ProjectId, Removed, ThreadId,
    mcp::{
        Changed, Connect, ConnectParams, Connector, Connectors, ConnectorsAnswer, List, Listed, Probe, Remove, Save,
        SaveParams, Scope, Server, Test, Toggle, ToggleParams, Tool, Way,
    },
    policy::Rule,
    projects::Project,
    threads::Thread,
};
use link::{Link, Trouble};
use links::Kept;
use parking_lot::Mutex;
use safe::{Grant, Own, Safe};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    env,
    time::Duration,
};
use tokio::{
    sync::oneshot,
    time::{Instant, timeout},
};

/// What a test has to show for itself in this time.
const TEST: Duration = Duration::from_secs(12);
const PRESETS: &str = include_str!("presets.json");

/// What is here only while the core runs.
#[derive(Default)]
pub struct Mcp {
    pub safe: Safe,
    links: links::Links,
    /// What agents wait for, until its sender is gone. Two programs of a conversation may use the same number.
    calls: Mutex<HashMap<door::Call, Vec<oneshot::Sender<()>>>>,
    /// The servers whose own instructions an agent already found in a [search].
    told: Mutex<HashSet<(ThreadId, String)>>,
    /// The sign-ins that are open, or did not go through, by server.
    attempts: Mutex<HashMap<String, signin::Attempt>>,
    renewals: Shared<String, Option<oauth::Tokens>>,
}

impl Row for Server {
    const TABLE: &'static str = "mcp_servers";
    const NAME: &'static str = "MCP server";
    type Id = String;

    fn id(&self) -> String {
        self.id.clone()
    }

    fn written(&self, _: String, tx: &mut Tx) {
        changed(tx);
    }
}

/// The servers are not what they were, or who is signed in there. Clients look again, and the mailboxes follow.
fn changed(tx: &mut Tx) {
    tx.emit(&Changed {});
    tx.then(mochis::mail::follow);
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(list);
    routes.write::<Save>(save);
    routes.write::<Toggle>(|tx, ToggleParams { id, enabled }| {
        let server = tx.edit(id, |server: &mut Server| server.enabled = enabled)?;
        end(tx, &server.id);
        Ok(server)
    });
    routes.write::<Remove>(|tx, ById { id }| {
        if !tx.remove::<Server>(id.clone())? {
            return Err(Error::missing(Server::NAME, id));
        }
        Kept::forget(tx, id.clone())?;
        if let Some(mut grant) = Safe::change(tx.app, |held| held.servers.remove(&id))?.and_then(|own| own.grant) {
            tokens::forget(&mut grant);
        }
        end(tx, &id);
        changed(tx);
        Ok(Removed { removed: true })
    });
    routes.call::<Test, _>(test);
    routes.read::<Connectors>(|view, params| Ok(ConnectorsAnswer { connectors: connectors(view, params.agent_id)? }));
    routes.write::<Connect>(connect);
    signin::routes(routes);
}

pub fn start(app: &'static App) -> Result<()> {
    app.mcp.safe.open(&app.dir, &app.secrets.known)?;
    let has = "SELECT id FROM mcp_servers UNION ALL SELECT id FROM remotes UNION ALL SELECT id FROM triggers";
    let has: HashSet<String> = app.read(|view| view.all(has, [], |row| row.get(0)))?.into_iter().collect();
    let has = |id: &str| has.contains(id);
    // It is tried again when the next core starts.
    Safe::sweep(app, has).unwrap_or_else(|error| log!("the keys of what was removed: {error:?}"));
    Ok(())
}

fn all(db: &Db) -> Result<Vec<Server>> {
    db.rows("ORDER BY rowid", [])
}

/// Whether a conversation has a server. A mochi may have a word of its own about it, which goes for its subagents too.
fn reaches(server: &Server, project: Option<ProjectId>, mochi: Option<MochiId>) -> bool {
    let own = mochi.and_then(|mochi| server.agents.get(&mochi)).copied();
    server.enabled
        && own.unwrap_or_else(|| match server.scope {
            Scope::Global => true,
            Scope::Projects => project.is_some_and(|project| server.project_ids.contains(&project)),
        })
}

/// The servers of a conversation at this moment. One where the person has to sign in first is nobody's yet.
fn of(app: &App, db: &Db, thread: &Thread) -> Result<Vec<Server>> {
    if policy::forbids(Rule::Mcp) || thread.context_mode.as_ref().is_some_and(|context| !context.mcp) {
        return Ok(vec![]);
    }
    let whose = |thread: ThreadId| Ok::<_, Error>(mochis::of_thread(db, thread)?.map(|mochi| mochi.profile.id));
    let mochi = match whose(thread.id)? {
        None => thread.parent_thread_id.map(whose).transpose()?.flatten(),
        own => own,
    };
    let is_open = |server: &Server| match &server.way {
        Way::Http { oauth: Some(_), .. } => {
            app.mcp.safe.of(&server.id).grant.is_some_and(|grant| grant.is_good(server))
        }
        _ => true,
    };
    let has = |server: &Server| reaches(server, thread.project_id, mochi) && is_open(server);
    Ok(all(db)?.into_iter().filter(has).collect())
}

/// What the agent of a conversation is started with. One that cannot look for a tool by itself would send the
/// description of every one with each request.
pub fn entries(app: &App, db: &Db, thread: &Thread) -> Result<Vec<agents::Server>> {
    let door = format!("{}{}", app.url, door::ROUTE);
    let entry = |server: Server| {
        let Kept { edition, .. } = Kept::of(db, server.id.clone())?;
        let url = format!("{door}/{}", server.id);
        Ok(agents::Server { name: format!("boite-managed-{}", server.id), url, edition })
    };
    let entries = of(app, db, thread)?.into_iter().map(entry).collect::<Result<Vec<_>>>()?;
    if entries.is_empty() || app.providers.get(&thread.provider_id)?.can("toolSearch") {
        return Ok(entries);
    }
    let edition = entries.iter().fold(0_u64, |all, entry| all.wrapping_mul(31).wrapping_add(entry.edition));
    Ok(vec![agents::Server { name: "mcp".into(), url: door, edition }])
}

/// The servers, as a mochi has them.
fn connectors(db: &Db, mochi: MochiId) -> Result<Vec<Connector>> {
    db.get::<Mochi>(mochi)?;
    let may = !policy::forbids(Rule::Mcp);
    let connector = |server: Server| {
        let kept = Kept::of(db, server.id.clone())?;
        let tools = kept.lists.get("tools/list").map(|tools| tools.iter().map(brief).collect());
        Ok(Connector { on: may && reaches(&server, None, Some(mochi)), server, tools })
    };
    all(db)?.into_iter().map(connector).collect()
}

/// Has a mochi have a server or not, whatever the others have.
fn connect(tx: &mut Tx, ConnectParams { id, agent_id, enabled }: ConnectParams) -> Result<Connector> {
    let known = mochis::all(tx)?.into_iter().map(|mochi| mochi.profile.id).collect::<Vec<_>>();
    if !known.contains(&agent_id) {
        return Err(Error::missing(Mochi::NAME, agent_id));
    }
    tx.edit(id.clone(), |server: &mut Server| {
        server.agents.retain(|mochi, _| known.contains(mochi) && *mochi != agent_id);
        // What it would have anyway is no choice of its own.
        if enabled != (server.scope == Scope::Global) {
            server.agents.insert(agent_id, enabled);
        }
    })?;
    let mut all = connectors(tx, agent_id)?;
    all.retain(|connector| connector.server.id == id);
    all.pop().ok_or_else(|| Error::missing(Server::NAME, id))
}

/// Whether one of several mochis has a server when it is on.
fn is_linked(server: &Server, mochis: &[MochiId]) -> bool {
    let server = Server { enabled: true, ..server.clone() };
    mochis.iter().any(|mochi| reaches(&server, None, Some(*mochi)))
}

pub fn linked(db: &Db, mochis: &[MochiId]) -> Result<Vec<String>> {
    Ok(all(db)?.into_iter().filter(|server| is_linked(server, mochis)).map(|server| server.name).collect())
}

/// A mochi made of others has the servers that one of them had, and no other.
pub fn gather(tx: &mut Tx, mochi: MochiId, from: &[MochiId]) -> Result<()> {
    for mut server in all(tx)? {
        let has = is_linked(&server, from);
        if has != (server.scope == Scope::Global) {
            server.agents.insert(mochi, has);
            tx.put(&server)?;
        }
    }
    Ok(())
}

async fn list(Ctx { app, client, .. }: Ctx, _: api::Empty) -> Result<Listed> {
    let servers = app.read(|view| all(view))?;
    let is_missing =
        |server: &&Server| matches!(&server.way, Way::Stdio { command, .. } if host::locate(command).is_none());
    Ok(Listed {
        missing: servers.iter().filter(is_missing).map(|server| server.id.clone()).collect(),
        presets: serde_json::from_str(PRESETS)?,
        encrypted: app.hub.lock().is_sealed(client),
        servers,
    })
}

fn save(tx: &mut Tx, asked: SaveParams) -> Result<Server> {
    let (env, headers) = (asked.secret_env.clone(), asked.secret_headers.clone());
    if env.values().chain(headers.values()).any(Option::is_some) {
        check_link(tx.app, tx.client, "mcp.save: credentials travel only over an encrypted link")?;
    }
    let is_new = asked.id.is_none();
    let projects = tx.rows::<Project>("WHERE NOT coalesce(data ->> 'archived', 0)", [])?;
    let has = |id| projects.iter().any(|project| project.id == id && project.kind.is_none());
    let mut server = check::server(asked, &all(tx)?, has)?;
    if is_new && matches!(&server.way, Way::Stdio { command, .. } if host::locate(command).is_none()) {
        // It could only fail, in every conversation.
        server.enabled = false;
    }
    let Kept { edition, .. } = Kept::of(tx, server.id.clone())?;
    let edition = edition.max(tx.now.0 as u64) + 1;
    Kept { edition, ..Kept::default() }.put(tx, server.id.clone())?;
    tx.put(&server)?;
    Safe::change(tx.app, |held| {
        let own = held.servers.entry(server.id.clone()).or_default();
        safe::patch(&mut own.env, env, &server.secret_env_keys);
        safe::patch(&mut own.headers, headers, &server.secret_header_keys);
        let is_it = |grant: &Grant| matches!(&server.way, Way::Http { url, oauth: Some(_) } if *url == grant.url);
        if let Some(mut grant) = own.grant.take_if(|grant| !is_it(grant)) {
            tokens::forget(&mut grant);
            tx.app.mcp.attempts.lock().remove(&server.id);
        }
    })?;
    end(tx, &server.id);
    Ok(server)
}

/// One that comes from the Boite before this one. Unless it `goes_on` here, its person turns it on.
pub fn take_over(tx: &mut Tx, server: Server, own: Own, goes_on: bool) -> Result<()> {
    let kept = Kept { edition: tx.now.0 as u64, ..Kept::default() };
    kept.put(tx, server.id.clone())?;
    Safe::change(tx.app, |held| held.servers.insert(server.id.clone(), own))?;
    tx.put(&Server { enabled: server.enabled && goes_on, ..server })
}

/// What it was started with is not what it should be any more.
fn end(tx: &mut Tx, id: &str) {
    let id = id.to_string();
    tx.then(move |app| links::close(app, &id));
}

async fn test(Ctx { app, .. }: Ctx, ById { id }: ById) -> Result<Probe> {
    policy::check(Rule::Mcp)?;
    let (server, kept, folder) = app.read(|view| {
        let server = view.get::<Server>(id)?;
        let project = server.project_ids.first().map(|project| view.get::<Project>(*project)).transpose()?;
        Ok((server.clone(), Kept::of(view, server.id.clone())?, project.map(|project| project.path)))
    })?;
    let folder = folder.unwrap_or_else(|| env::temp_dir().to_string_lossy().into());
    let started = Instant::now();
    let tried = timeout(TEST, async {
        let link = Link::open(app, &server, app.mcp.safe.of(&server.id), &folder).await?;
        let tools = links::all(&link, "tools/list").await;
        link.end();
        Ok((link.about.clone(), tools?))
    });
    let tried = tried.await.unwrap_or_else(|_| Err(Trouble::silent()));
    let latency_ms = started.elapsed().as_millis() as u64;
    let (about, tools) = match tried {
        Ok(tried) => tried,
        Err(trouble) => {
            let error = Some(trouble.text().into());
            let Trouble::Failed { why, status, .. } = trouble else {
                return Ok(Probe { latency_ms, error, ..Probe::default() });
            };
            return Ok(Probe { latency_ms, error, failure: Some(why), status, ..Probe::default() });
        }
    };
    links::keep(app, &server.id, kept.edition, |kept| {
        kept.about = Some(about.clone());
        kept.lists.insert("tools/list".into(), tools.clone());
    })?;
    let said = |name: &str| about["serverInfo"][name].as_str().map(str::to_string);
    let (server_name, server_version) = (said("name"), said("version"));
    let tools = tools.iter().take(250).map(tool).collect();
    Ok(Probe { ok: true, latency_ms, server_name, server_version, tools, ..Probe::default() })
}

/// A tool in a list that says no more than its name.
fn brief(listed: &Value) -> Tool {
    Tool { description: None, ..tool(listed) }
}

fn tool(listed: &Value) -> Tool {
    let text = |field: &str| listed[field].as_str().map(str::to_string);
    Tool {
        name: text("name").unwrap_or_default(),
        description: text("description"),
        read_only: (listed["annotations"]["readOnlyHint"] == true).then_some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_server_reaches_whom_its_person_chose() {
        let (project, mochi) = (ProjectId::new(), MochiId::new());
        // Whether it is on, its scope, what the mochi has of its own, and whether it reaches: a conversation of the
        // project, another one, the mochi.
        let cases = [
            (true, "global", None, [true, true, true]),
            (true, "projects", None, [true, false, false]),
            (true, "global", Some(false), [true, true, false]),
            (true, "projects", Some(true), [true, false, true]),
            (false, "global", Some(true), [false, false, false]),
        ];
        for (enabled, scope, own, expected) in cases {
            let agents = own.map_or_else(|| json!({}), |own| json!({ mochi.as_str(): own }));
            let server = json!({ "id": "one", "name": "One", "transport": "stdio", "command": "one", "args": [],
                "enabled": enabled, "scope": scope, "projectIds": [project], "env": {}, "headers": {}, "envKeys": [],
                "headerKeys": [], "secretEnvKeys": [], "secretHeaderKeys": [], "agents": agents });
            let server = serde_json::from_value::<Server>(server).unwrap();
            let found = [(Some(project), None), (Some(ProjectId::new()), None), (None, Some(mochi))];
            let found = found.map(|(project, mochi)| reaches(&server, project, mochi));
            assert_eq!(found, expected, "{enabled} {scope} {own:?}");
        }
    }
}
