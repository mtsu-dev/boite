//! A conversation that an agent starts on another machine. It is an ordinary one there, and no child: its first answer
//! comes back in a letter.

use super::{
    Wish, admit, ask, called, here, named, there, unread,
    wire::{Brief, Parent, Route, Runs},
};
use crate::{
    App, Caller, agent,
    error::{Result, refuse},
    group::{self, Member, ask as operations},
    projects,
    router::Ctx,
    store::{Db, Tx},
    team::spawn::Wanted,
    threads, turns, words,
};
use api::{
    ThreadId,
    agent::{SpawnThreadParams, Spawned, ThreadLink},
    context::Asked as Context,
    projects::Project,
    threads::{CreateParams, NewWorktree, Thread},
};

/// No connection has this number: nobody here asked for it.
pub const NOBODY: u64 = 0;

/// Has `from` start a conversation on `machine`. The same request again gets the same one.
pub async fn spawn(ctx: Ctx, from: Thread, asked: SpawnThreadParams, title: String, machine: &str) -> Result<Spawned> {
    let (app, source) = (ctx.app, from.id);
    let SpawnThreadParams { project, prompt, worktree, context, request_id, model, effort, speed, .. } = asked;
    let (to, own) = app.read(|view| Ok((named(view, machine, "agent.spawn")?, projects::of(view, &from)?)))?;
    let Some(own) = own.filter(|_| from.agent_session_id.is_none()) else {
        refuse!("agent.spawn.machine: only the thread of a project starts another one on {}", to.card.name);
    };
    let key = format!("{source}:{request_id}");
    let print =
        there::short(&(&to.card.core_id, &project, &prompt, &title, worktree, &context, (&model, &effort, &speed)))?;
    if let Some(spawned) = app.read(|view| started(view, &key, &print))? {
        return Ok(spawned);
    }
    let (route, _) = there::route(app, &from, &to, &Wanted { model, effort, speed, ..Wanted::default() }).await?;
    // Unlike a child, it goes as fast as the one that starts it, on the same model.
    let is_same = (&route.provider_id, &route.model) == (&from.provider_id, &from.model);
    let speed = route.speed.or_else(|| from.speed.clone().filter(|_| is_same));
    let route = Route { speed, ..route };
    let brief = Brief {
        from: Parent {
            thread_id: source,
            title: words::start(&from.title, 200),
            project_id: own.id.to_string(),
            project: own.name,
            incognito: None,
        },
        project,
        prompt: prompt.trim().into(),
        title,
        worktree: worktree == Some(true),
        context,
        request_id,
        agent: Runs { route, permission_mode: from.permission_mode },
    };
    let wish = Wish {
        what: "start threads for another machine",
        lets: "start threads there",
        why: "what the thread is for",
        then: "; if the thread started there, the same --request-id answers it".into(),
    };
    let spawned = ask::<operations::StartThread>(app, &to, &brief, wish).await?;
    let thread = spawned.thread.read().map_err(|_| unread(&to))?;
    let (id, name) = (thread.id, &to.card.name);
    if spawned.address.core_id != to.card.core_id || spawned.address.thread_id != id {
        return Err(unread(&to));
    }
    let machine = app.read(|view| Ok(called(&group::others(view, app)?, &to)))?;
    let spawned = Spawned { machine: Some(machine), ..spawned };
    app.write_for(ctx.caller, Some(ctx.client), |tx| {
        if started(tx, &key, &print)?.is_some() {
            return Ok(());
        }
        turns::remember(tx, Some(&key), serde_json::to_string(&(&print, &spawned))?)?;
        if tx.get::<Thread>(source)?.archived {
            refuse!("an archived thread cannot start threads; {id} already started on {name}");
        }
        agent::started_there(tx, id, &from, brief.prompt.clone())?;
        let project = spawned.project.clone();
        let text = format!("Started thread \"{}\" ({id}) in project {project} on {name}.", thread.title);
        let link = ThreadLink {
            thread_id: id,
            title: thread.title.clone(),
            project_id: thread.project_id,
            project: Some(project),
            machine: Some(name.clone()),
        };
        agent::note(tx, source, text, link)
    })?;
    Ok(spawned)
}

/// What a request already started elsewhere.
fn started(db: &Db, key: &str, print: &str) -> Result<Option<Spawned>> {
    let Some(made) = turns::made::<String>(db, Some(key))? else { return Ok(None) };
    match serde_json::from_str::<(String, Spawned)>(&made) {
        Ok((before, spawned)) if before == print => Ok(Some(spawned)),
        _ => refuse!("agent.spawn.requestId was already used for different content"),
    }
}

/// The other end of that: starts one here, as an agent of this machine would.
pub async fn start(app: &'static App, from: Member, brief: Brief) -> Result<Spawned> {
    let Brief { from: by, project, prompt, title, worktree, context, request_id, agent } = brief;
    for (what, text) in [("title", &by.title), ("project", &by.project)] {
        check("thread.start", &format!("from.{what}"), text, 200)?;
    }
    check("thread.start", "project", &project, 4096)?;
    let project = app.read(|view| {
        admit(view, &from)?;
        threads::project(view, &project)
    })?;
    let by = ThreadLink {
        thread_id: by.thread_id,
        title: by.title,
        project_id: by.project_id.parse().ok(),
        project: Some(by.project),
        machine: Some(from.card.name.clone()),
    };
    let new =
        New { what: "thread.start", by, is_mochi: false, project, prompt, title, worktree, context, request_id, agent };
    open(app, &from, new, |tx, _| admit(tx, &from)).await
}

fn check(what: &str, field: &str, text: &str, most: usize) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > most {
        refuse!("{what}.{field}: expected 1 to {most} characters");
    }
    Ok(())
}

/// What another machine has begin in a project here, and for whom.
pub struct New {
    /// The method that asks, for what it reads.
    pub what: &'static str,
    pub by: ThreadLink,
    pub is_mochi: bool,
    pub project: Project,
    pub prompt: String,
    pub title: String,
    pub worktree: bool,
    pub context: Option<Context>,
    pub request_id: String,
    pub agent: Runs,
}

/// Starts it, or gives what the same request started before. `allowed` is asked again once it exists.
pub async fn open(
    app: &'static App,
    from: &Member,
    new: New,
    allowed: impl FnOnce(&mut Tx, ThreadId) -> Result<()>,
) -> Result<Spawned> {
    let New { what, by, is_mochi, project, prompt, title, worktree, context, request_id, agent: mut runs } = new;
    // Not its title over there, which may have changed since.
    let route = runs.route.strict.then_some(&runs.route);
    let print = there::short(&(project.id, &prompt, &title, worktree, &context, route))?;
    for (field, text, most) in
        [("prompt", &prompt, agent::PROMPT), ("title", &title, agent::TITLE), ("requestId", &request_id, 128)]
    {
        check(what, field, text, most)?;
    }
    let machine = &from.card.core_id;
    let key = format!("{machine}:{}:{request_id}", by.thread_id);
    // What the request became, and what it asked for.
    let made = |db: &Db| {
        let Some(made) = turns::made::<String>(db, Some(&key))? else { return Ok(None) };
        match made.split_once(' ') {
            Some((id, before)) if before == print => Ok(id.parse::<ThreadId>().ok()),
            _ => refuse!("{what}.requestId was already used for different content"),
        }
    };
    let answer = |id| {
        let spawned = app.read(|view| agent::spawned(view, id))?;
        let address = api::letters::Address { core_id: app.keys.id.clone(), ..spawned.address };
        Ok(Spawned { address, ..spawned })
    };
    let (known, stand_in) = app.read(|view| {
        let stand_in = here::stand_in(view, &runs.route.provider_id, projects::folder_of(&project, "")?)?;
        let model = runs.route.model.clone();
        Ok((made(view)?, Thread { project_id: Some(project.id), model, ..stand_in }))
    })?;
    if let Some(id) = known {
        return answer(id);
    }
    // Unlike a child, it works on what its account starts on where the model of its starter is not.
    if !runs.route.strict && !here::has(app, &stand_in, &runs.route).await? {
        (runs.route.model, runs.route.effort) = (None, None);
    }
    let chosen = here::route(app, &stand_in, &runs.route, &group::own_name()).await?;
    app.providers.get(&chosen.provider_id)?.runnable()?;
    let new = CreateParams {
        project_id: project.id,
        provider_id: chosen.provider_id,
        account_id: chosen.account_id,
        title: Some(title.trim().into()),
        cwd: None,
        worktree: worktree.then(NewWorktree::default),
        speed: runs.route.speed.filter(|_| chosen.model.is_some()),
        model: chosen.model,
        effort: chosen.effort,
        permission_mode: Some(runs.permission_mode),
        incognito: false,
        context,
        client_request_id: None,
        preparation_id: None,
        subscribe: false,
        first: None,
    };
    let thread = threads::create(Ctx { app, caller: Caller::Core, client: NOBODY }, new, None, |tx, id| {
        if made(tx)?.is_some() {
            refuse!("{what}: this request is already being served");
        }
        // A worktree can take longer to make than its owner or the group needs to change their mind.
        allowed(tx, id)?;
        turns::remember(tx, Some(&key), format!("{id} {print}"))?;
        let by = agent::By { link: by, machine: Some(machine.clone()), is_mochi };
        agent::begin(tx, id, by, prompt)
    })
    .await?;
    answer(thread.read()?.id)
}
