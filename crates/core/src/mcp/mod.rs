//! MCP servers: a person sets one up once, and every agent has its tools.
//!
//! A server is a row, and what opens it is in a [file](safe) apart. An agent is given an address of this core for each
//! server that [reaches] its conversation, and its own token opens them. The [door] there starts a server that is a
//! program once something is asked that is not [known](kept) of it, and [passes](pass) all that is said on to one at an
//! address. Whether an agent may have a server is read from the row at every call, so whatever changes counts at once.

mod check;
mod cover;
mod discover;
pub mod door;
pub mod gmail;
mod kept;
mod landing;
mod launch;
pub mod link;
mod oauth;
pub mod own;
mod page;
mod pass;
mod probe;
pub mod safe;
mod schema;
mod search;
mod session;
pub mod signin;
mod tokens;

use crate::{
    App,
    error::{Error, Result, log},
    mochis::{self, Mochi},
    policy, protected,
    router::{Ctx, Routes},
    secrets::check_link,
    shared::Shared,
    store::{Db, Document, Row, Tx},
    turns::prepared,
};
use api::{
    ById, MochiId, ProjectId, Removed, ThreadId,
    core::Overheard,
    mcp::{
        Changed, Connect, ConnectParams, Connector, Connectors, ConnectorsAnswer, List, Listed, Remove, Save,
        SaveParams, Scope, Server, Test, Toggle, ToggleParams, Values, Way,
    },
    policy::Rule,
    projects::Project,
    threads::Thread,
};
use host::ChildId;
use kept::Kept;
use parking_lot::Mutex;
use safe::{Grant, Own, Safe};
use std::collections::{HashMap, HashSet};
use tokio::sync::{Notify, watch};

const PRESETS: &str = include_str!("presets.json");

/// What is here only while the core runs.
#[derive(Default)]
pub struct Mcp {
    pub safe: Safe,
    sessions: session::Sessions,
    /// The programs that run for an agent, and in which conversation.
    pub servers: Mutex<HashMap<ChildId, ThreadId>>,
    visits: pass::Visits,
    files: own::Files,
    mails: gmail::Mails,
    /// Rings when an agent may not have a server any more that it had.
    cuts: watch::Sender<()>,
    /// The sign-ins that go on, or did not go through, by server.
    attempts: Mutex<HashMap<String, signin::Attempt>>,
    renewals: Shared<String, Option<String>>,
    /// Rings when a token is another one, or may be renewed again.
    moved: Notify,
}

impl Mcp {
    /// An agent starts. What the one before it left is gone.
    pub fn begin(&self, thread: ThreadId, env: session::Env) {
        self.visits.end(|visit| visit.thread == thread);
        self.sessions.begin(thread, env);
    }

    pub fn leave(&self, thread: ThreadId) {
        self.visits.end(|visit| visit.thread == thread);
        self.sessions.leave(thread);
    }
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
        let server = installed(tx, &id)?;
        if server.enabled == enabled {
            return Ok(server);
        }
        end(tx, &id);
        tx.edit(id, |server: &mut Server| server.enabled = enabled)
    });
    routes.write::<Remove>(|tx, ById { id }| {
        installed(tx, &id)?;
        forget(tx, &id)?;
        Ok(Removed { removed: true })
    });
    routes.call::<Test, _>(probe::test);
    routes.read::<Connectors>(|view, params| {
        Ok(ConnectorsAnswer { connectors: connectors(view, mochi(view, &params.agent_id)?)? })
    });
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
    host::task::spawn(tokens::keep(app));
    Ok(())
}

fn all(db: &Db) -> Result<Vec<Server>> {
    db.rows("ORDER BY rowid", [])
}

fn installed(db: &Db, id: &str) -> Result<Server> {
    let server = db.find(id.to_string())?;
    server.ok_or_else(|| Error::Invalid("id must be an installed MCP server id".into()))
}

fn mochi(db: &Db, id: &str) -> Result<MochiId> {
    let known = id.parse().ok().map(|id| db.find::<Mochi>(id)).transpose()?.flatten();
    let known = known.map(|mochi| mochi.profile.id);
    known.ok_or_else(|| Error::Invalid("agentId must be the id of a mochi on this machine".into()))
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

/// The mochi that a conversation works for: it lives there, or in the one that started it.
fn whose(db: &Db, thread: &Thread) -> Result<Option<MochiId>> {
    let places = [Some(thread.id), thread.parent_thread_id].into_iter().flatten();
    let mochis = places.map(|place| mochis::of_thread(db, place)).collect::<Result<Vec<_>>>()?;
    Ok(mochis.into_iter().flatten().next().map(|mochi| mochi.profile.id))
}

/// Whether a conversation has a server at this moment, as it was in an edition. One that is `asked` may just have lost
/// its sign-in, and that is what its agent is told.
fn has(app: &'static App, thread: ThreadId, server: &str, edition: u64, asked: bool) -> bool {
    let has = app.read(|view| {
        let thread = prepared::conversation(app, view, thread)?;
        let servers = if asked { within_reach(view, &thread) } else { of(app, view, &thread) }?;
        Ok(servers.iter().any(|known| known.id == server) && Kept::of(view, server.into())?.edition == edition)
    });
    has.unwrap_or(false)
}

/// Whether a conversation is one with servers. They run outside of a [closed room](protected).
fn may_have_any(db: &Db, thread: &Thread) -> Result<bool> {
    Ok(thread.context_mode.as_ref().is_none_or(|context| context.mcp) && !protected::is_bound(db, thread.id)?)
}

/// The servers that are there for a conversation at this moment.
fn within_reach(db: &Db, thread: &Thread) -> Result<Vec<Server>> {
    if policy::forbids(Rule::Mcp) || !may_have_any(db, thread)? {
        return Ok(vec![]);
    }
    let mochi = whose(db, thread)?;
    Ok(all(db)?.into_iter().filter(|server| reaches(server, thread.project_id, mochi)).collect())
}

/// The same, without those where the person has to sign in first.
fn of(app: &App, db: &Db, thread: &Thread) -> Result<Vec<Server>> {
    let is_open = |server: &Server| match &server.way {
        Way::Http { oauth: Some(_), .. } => {
            app.mcp.safe.of(&server.id).grant.is_some_and(|grant| grant.is_good(server))
        }
        _ => true,
    };
    Ok(within_reach(db, thread)?.into_iter().filter(is_open).collect())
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
    let may = !policy::forbids(Rule::Mcp);
    let connector = |server: Server| {
        let tools = Kept::of(db, server.id.clone())?.tools();
        Ok(Connector { on: may && reaches(&server, None, Some(mochi)), server, tools })
    };
    all(db)?.into_iter().map(connector).collect()
}

/// Has a mochi have a server or not, whatever the others have.
fn connect(tx: &mut Tx, ConnectParams { id, agent_id, enabled }: ConnectParams) -> Result<Connector> {
    let before = installed(tx, &id)?;
    let own = mochi(tx, &agent_id)?;
    let known = mochis::all(tx)?.into_iter().map(|mochi| mochi.profile.id).collect::<Vec<_>>();
    let mut server = before.clone();
    server.agents.retain(|mochi, _| known.contains(mochi) && *mochi != own);
    // What it would have anyway is no choice of its own.
    if enabled != (server.scope == Scope::Global) {
        server.agents.insert(own, enabled);
    }
    if server != before {
        tx.put(&server)?;
        if !enabled {
            tx.then(move |app| close(app, &server.id, Some(own)));
        }
    }
    let connector = connectors(tx, own)?.into_iter().find(|connector| connector.server.id == id);
    connector.ok_or_else(|| Error::missing(Server::NAME, id))
}

/// The program of a server is not on this machine.
fn is_missing(server: &Server, own: &Values) -> bool {
    matches!(&server.way, Way::Stdio { command, .. } if !launch::is_there(command, &[&server.env, own]))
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
    let missing = servers.iter().filter(|server| is_missing(server, &app.mcp.safe.of(&server.id).env));
    Ok(Listed {
        missing: missing.map(|server| server.id.clone()).collect(),
        presets: serde_json::from_str(PRESETS)?,
        encrypted: app.hub.lock().overheard(client) == Overheard::Never,
        servers,
    })
}

fn save(tx: &mut Tx, asked: SaveParams) -> Result<Server> {
    let (env, headers) = (asked.secret_env.clone(), asked.secret_headers.clone());
    if env.values().chain(headers.values()).any(Option::is_some) {
        check_link(tx.app, tx.client, "mcp.save: credentials do not travel in plain outside a private network")?;
    }
    let is_new = asked.id.is_none();
    let projects = tx.rows::<Project>("WHERE NOT coalesce(data ->> 'archived', 0)", [])?;
    let has = |id| projects.iter().any(|project| project.id == id && project.kind.is_none());
    let before = asked.id.clone().map(|id| tx.find::<Server>(id)).transpose()?.flatten();
    let mut server = check::server(asked, &all(tx)?, has)?;
    if is_new && is_missing(&server, &Values::new()) {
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
        }
        let is_it = |old: &Server| match (&old.way, &server.way) {
            (Way::Http { url: old, .. }, Way::Http { url, oauth: Some(_) }) => old == url,
            _ => false,
        };
        if !before.as_ref().is_some_and(is_it) {
            // A sign-in is for one address.
            tx.app.mcp.attempts.lock().remove(&server.id);
        }
    })?;
    end(tx, &server.id);
    Ok(server)
}

pub fn forget(tx: &mut Tx, id: &str) -> Result<()> {
    tx.remove::<Server>(id.into())?;
    Kept::forget(tx, id.into())?;
    tx.app.mcp.attempts.lock().remove(id);
    if let Some(mut grant) = Safe::change(tx.app, |held| held.servers.remove(id))?.and_then(|own| own.grant) {
        tokens::forget(&mut grant);
    }
    end(tx, id);
    changed(tx);
    Ok(())
}

/// One that comes from the Boite before this one. Unless it `goes_on` here, its person turns it on.
pub fn take_over(tx: &mut Tx, server: Server, own: Own, goes_on: bool) -> Result<()> {
    let kept = Kept { edition: tx.now.0 as u64, ..Kept::default() };
    kept.put(tx, server.id.clone())?;
    let grant = own.grant.map(|grant| Grant { is_shared: true, ..grant });
    let own = Own { grant, ..own };
    Safe::change(tx.app, |held| held.servers.insert(server.id.clone(), own))?;
    tx.put(&Server { enabled: server.enabled && goes_on, ..server })
}

/// What it was started with is not what it should be any more.
fn end(tx: &mut Tx, id: &str) {
    let id = id.to_string();
    tx.then(move |app| close(app, &id, None));
}

/// Has the agents that may not have a server any more lose it, or only those that work for one mochi.
fn close(app: &'static App, id: &str, mochi: Option<MochiId>) {
    let is_its = |thread: &ThreadId| {
        let its = app.read(|view| Ok(whose(view, &view.get::<Thread>(*thread)?)? == mochi));
        mochi.is_none() || its.unwrap_or(true)
    };
    let threads = app.mcp.sessions.threads().into_iter().filter(is_its).collect::<HashSet<_>>();
    let now = app.read(|view| {
        let is_on = view.find::<Server>(id.into())?.is_some_and(|server| server.enabled);
        Ok(is_on.then_some(Kept::of(view, id.into())?.edition))
    });
    // The answer to whoever changed it was faster than this: a session may have begun since, with what is true now.
    let now = now.ok().flatten().filter(|_| mochi.is_none());
    app.mcp.sessions.close(id, |session| threads.contains(&session.thread) && now != Some(session.edition));
    if mochi.is_none() {
        app.mcp.visits.end(|visit| visit.server == id);
        app.mcp.mails.leave(id);
    }
    app.mcp.cuts.send_replace(());
}

/// The administrator decided something else about servers. Those of the person's own file are not Boite's.
pub fn ruled(app: &'static App) {
    if policy::forbids(Rule::Mcp) {
        signin::give_up(app);
    }
    app.mcp.moved.notify_one();
    app.mcp.sessions.end(|session| !own::is_own(&session.entry));
    app.mcp.visits.end(|_| true);
    app.mcp.cuts.send_replace(());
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
