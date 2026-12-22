//! What a person says of a mochi: who it is, what it runs on, what it may spend.

use super::{Mochi, household, pictures, put_household, routines, wakes};
use crate::{
    error::{Error, Result, refuse},
    providers::models,
    store::Tx,
    team, threads, turns,
};
use api::{
    MochiId, MochiSessionId, ThreadId,
    accounts::Account,
    mochis::{
        Config, ConfigureParams, Draft, Grant, GrantsParams, Limits, Notify, Opened, Profile, ProjectOf, Rights,
        SaveParams, Selection, Session, Standing,
    },
    projects::{Project, ProjectKind},
    providers::Model,
    threads::{ArchiveParams, Thread, TitleSource, UpdateParams},
    turns::Operation,
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const INTRODUCE: &str = "You were just created. Introduce yourself to the user in two sentences. Read your instructions and create the routines they call for (for example \"check every day\" means a daily routine, with `boite mochi schedule`; one that only watches for something gets a \"check\"). Then look at your projects over the last four weeks: their threads (`boite threads`), pull requests and CI; check that something is still open before you call it open. Propose one to three routines that would save the user time, one line each, and create none of them until the user says which. End with what you will do and when.";
const INSTRUCTIONS_CHANGED: &str = "The user changed your instructions. Check that your routines still match them (`boite mochi routines`, `boite mochi schedule`, `boite mochi unschedule`) and tell the user in one or two lines what changes for them.";

const PROJECTS: usize = 50;
const ROUTES: usize = 32;
const GRANTS: usize = 200;

pub fn save(tx: &mut Tx, asked: SaveParams) -> Result<Profile> {
    let Some(id) = asked.id else {
        let draft = read(json!({ "status": "active", "rights": first_rights() }), asked.value)?;
        return Ok(born(tx, draft)?.profile);
    };
    let before = tx.get::<Mochi>(id)?;
    let Some(seen) = asked.expected_revision else {
        return Err(Error::Invalid("expectedRevision: expected the revision that was read".into()));
    };
    change(tx, before, seen, asked.value)
}

/// Some fields of a mochi are no longer what they were.
pub fn change(tx: &mut Tx, before: Mochi, seen: u64, given: Map<String, Value>) -> Result<Profile> {
    let draft = read(serde_json::to_value(&before.profile.own)?, given)?;
    refuse_older(&before, seen)?;
    let draft = checked(tx, draft, Some(&before))?;
    if let Some(config) = &before.config
        && draft.selection != before.profile.own.selection
        && !allows(tx, &before, config, &draft.selection)?
    {
        refuse!("selection.model: default model must be allowed by this agent policy");
    }
    rewrite(tx, before, draft)
}

fn refuse_older(mochi: &Mochi, seen: u64) -> Result<()> {
    let Profile { id, revision, .. } = mochi.profile;
    if revision != seen {
        refuse!("profile {id}: expected revision {revision}, received {seen}");
    }
    Ok(())
}

/// What is given takes the place of what was there, and `null` empties it.
fn read(before: Value, given: Map<String, Value>) -> Result<Draft> {
    let Value::Object(mut fields) = before else { return Err(Error::Invalid("value: expected an object".into())) };
    fields.extend(given);
    fields.retain(|_, value| !value.is_null());
    serde_json::from_value(Value::Object(fields)).map_err(|error| Error::Invalid(format!("value: {error}")))
}

/// What a new one may do, until its person says otherwise.
pub fn first_rights() -> Rights {
    let lines = |lines: &[&str]| lines.iter().map(|line| line.to_string()).collect();
    Rights {
        alone: lines(&["read", "search", "prepare a fix or a draft", "commit locally"]),
        ask: lines(&[
            "push",
            "merge",
            "send a message or a mail",
            "write to an outside service",
            "touch a server",
            "spend money",
        ]),
        never: lines(&["force-push", "delete a thread", "read a password"]),
    }
}

fn checked(tx: &Tx, draft: Draft, before: Option<&Mochi>) -> Result<Draft> {
    let before = before.map(|mochi| &mochi.profile.own);
    let avatar = text("avatar", &draft.avatar, 40, false)?;
    if avatar.starts_with("img:")
        && before.is_none_or(|before| before.avatar != avatar)
        && !pictures::has(tx.app, &avatar)
    {
        refuse!("avatar: {avatar} is no picture this machine holds; import it with agents.picture.put first");
    }
    let project_ids = draft.project_ids.unwrap_or_default();
    if project_ids.len() > PROJECTS || project_ids.iter().collect::<HashSet<_>>().len() != project_ids.len() {
        refuse!("projectIds: expected at most {PROJECTS} projects, each once");
    }
    let had = before.and_then(|before| before.project_ids.as_deref()).unwrap_or_default();
    for project in &project_ids {
        match project {
            ProjectOf::Here(id) if tx.get::<Project>(*id)?.kind == Some(ProjectKind::Drafts) => {
                refuse!("projectIds: drafts are the user's scratch space and cannot be entrusted to a mochi")
            }
            ProjectOf::There(id) if !had.contains(project) => {
                refuse!("projectIds: {id} is no project of this machine, which is in no group")
            }
            ProjectOf::Here(_) | ProjectOf::There(_) => {}
        }
    }
    if draft.watch_minutes.is_some_and(|minutes| !(5..=1440).contains(&minutes)) {
        refuse!("watchMinutes: expected 5 to 1440 minutes, or null");
    }
    Ok(Draft {
        name: text("name", &draft.name, 100, true)?,
        domain: text("domain", &draft.domain, 500, false)?,
        instructions: text("instructions", &draft.instructions, 32_000, false)?,
        avatar,
        selection: runnable(tx, draft.selection, before.map(|before| &before.selection))?,
        project_ids: Some(project_ids),
        pinned: draft.pinned.filter(|pinned| *pinned),
        notify: draft.notify.filter(|notify| *notify != Notify::WhenNeeded),
        rights: rights(draft.rights)?,
        ..draft
    })
}

pub fn text(field: &str, text: &str, longest: usize, needed: bool) -> Result<String> {
    let text = text.trim();
    if needed && text.is_empty() || text.chars().count() > longest {
        refuse!("{field}: expected {} to {longest} characters", if needed { 1 } else { 0 });
    }
    Ok(text.into())
}

/// Each line once, and nothing when there is none.
fn rights(rights: Option<Rights>) -> Result<Option<Rights>> {
    const LINES: usize = 8;
    let tidy = |lines: Vec<String>| {
        let mut kept: Vec<String> = vec![];
        for line in lines {
            let line = text("rights", &line, 120, true)?;
            if !kept.iter().any(|other| other.eq_ignore_ascii_case(&line)) {
                kept.push(line);
            }
        }
        if kept.len() > LINES {
            refuse!("rights: expected at most {LINES} lines in each list");
        }
        Ok(kept)
    };
    let Some(Rights { alone, ask, never }) = rights else { return Ok(None) };
    let rights = Rights { alone: tidy(alone)?, ask: tidy(ask)?, never: tidy(never)? };
    Ok(Some(rights).filter(|rights| *rights != Rights::default()))
}

/// A model its account offers. One that a mochi already runs on is kept, whatever became of it.
fn runnable(tx: &Tx, wanted: Selection, before: Option<&Selection>) -> Result<Selection> {
    if before == Some(&wanted) {
        return Ok(wanted);
    }
    let provider = tx.app.providers.get(&wanted.provider_id)?;
    let account = tx.get::<Account>(wanted.account_id)?;
    if account.provider_id != provider.id {
        refuse!("The account {} is not one of {}.", account.label, provider.name);
    }
    let Some(offered) = models::offered(tx, &provider, account.id)? else { return Ok(wanted) };
    let model = match &wanted.model {
        Some(id) => offered.iter().find(|model| model.id == *id),
        None => offered.iter().find(|model| model.default).or(offered.first()),
    };
    let Some(Model { id, effort, .. }) = model else {
        let known = offered.iter().map(|model| model.id.as_str()).collect::<Vec<_>>().join(", ");
        refuse!("selection.model: {} offers {known}", provider.name);
    };
    let is_level = |wanted: &String| effort.iter().flat_map(|known| &known.levels).any(|level| level.id == *wanted);
    Ok(Selection { model: Some(id.clone()), effort: wanted.effort.filter(is_level), ..wanted })
}

/// A new one, in a conversation where it introduces itself.
pub fn born(tx: &mut Tx, draft: Draft) -> Result<Mochi> {
    let own = checked(tx, draft, None)?;
    let (id, now) = (MochiId::new(), tx.now);
    let brain = super::folder::place(tx, id, &own.name)?;
    super::folder::create(&brain)?;
    let mut mochi = Mochi {
        profile: Profile { id, revision: 1, created_at: now, updated_at: now, own },
        session: Session {
            id: MochiSessionId::new(),
            revision: 1,
            created_at: now,
            updated_at: now,
            agent_id: id,
            thread_id: ThreadId::new(),
        },
        config: None,
        brain,
    };
    begin(tx, &mut mochi)?;
    routines::morning(tx, id, None)?;
    turns::go_on(tx, mochi.thread(), Operation::Event, INTRODUCE.into(), "Just created")?;
    Ok(mochi)
}

/// Its conversation, empty, where it works in a folder of its own.
fn begin(tx: &mut Tx, mochi: &mut Mochi) -> Result<()> {
    let Draft { name, selection, .. } = &mochi.profile.own;
    let id = mochi.profile.id.to_string();
    let cwd = tx.app.dir.join("agent-workspaces").join(&id).join(format!("agent-{id}"));
    std::fs::create_dir_all(&cwd)?;
    let account = tx.get::<Account>(selection.account_id)?;
    let thread = Thread {
        agent_session_id: Some(mochi.session.id),
        title: name.clone(),
        title_source: TitleSource::User,
        model: selection.model.clone(),
        effort: selection.effort.clone(),
        permission_mode: selection.permission_mode,
        ..threads::blank(tx.now, &account, cwd.to_string_lossy().into_owned())
    };
    mochi.session.thread_id = thread.id;
    tx.put(mochi)?;
    threads::open_new(tx, &thread).map(drop)
}

/// The conversation of one, made again when it was deleted.
pub fn open(tx: &mut Tx, id: MochiId) -> Result<Opened> {
    let mut mochi = tx.get::<Mochi>(id)?;
    if tx.find::<Thread>(mochi.thread())?.is_none() {
        mochi.session.revision += 1;
        mochi.session.updated_at = tx.now;
        begin(tx, &mut mochi)?;
    }
    Ok(Opened { thread_id: mochi.thread() })
}

/// Its conversation follows what is said of it.
fn rewrite(tx: &mut Tx, mut mochi: Mochi, own: Draft) -> Result<Profile> {
    let before = std::mem::replace(&mut mochi.profile.own, own);
    mochi.profile.revision += 1;
    mochi.profile.updated_at = tx.now;
    tx.put(&mochi)?;
    let (own, thread_id) = (&mochi.profile.own, mochi.thread());
    let Some(thread) = tx.find::<Thread>(thread_id)? else { return Ok(mochi.profile) };
    let archived = own.status == Standing::Archived;
    if archived != thread.archived {
        threads::archive(tx, ArchiveParams { thread_id, archived: Some(archived), only_if_idle: false })?;
    }
    let to = &own.selection;
    let moves = (to != &before.selection).then(|| to.clone());
    if thread.title != own.name || moves.is_some() {
        let change = UpdateParams {
            thread_id,
            title: Some(own.name.clone()),
            account_id: moves.as_ref().map(|to| to.account_id),
            expected_selection_version: None,
            model: moves.as_ref().map(|to| to.model.clone()),
            effort: moves.as_ref().map(|to| to.effort.clone()),
            speed: None,
            permission_mode: moves.as_ref().map(|to| to.permission_mode),
        };
        threads::update(tx, change)?;
    }
    if own.instructions != before.instructions && !archived {
        turns::go_on(tx, thread_id, Operation::Event, INSTRUCTIONS_CHANGED.into(), "Instructions changed")?;
    }
    wakes::consider(tx, mochi.profile.id)?;
    Ok(mochi.profile)
}

/// Whether one may run on a model: its account is granted, and its settings list it.
pub fn allows(tx: &Tx, mochi: &Mochi, config: &Config, to: &Selection) -> Result<bool> {
    // A route names no model as an empty one.
    let model = to.model.as_deref().or(config.default_route.model.as_deref()).unwrap_or_default();
    let same = |route: &api::team::Profile| {
        route.provider_id == to.provider_id && route.account_id == to.account_id && route.model == model
    };
    Ok(is_granted(tx, mochi.profile.id, to)? && config.allowed_routes.iter().any(same))
}

fn is_granted(tx: &Tx, mochi: MochiId, to: &Selection) -> Result<bool> {
    let grants = household(tx)?.grants;
    let of_account = grants.into_iter().find(|grant| grant.account_id == to.account_id);
    Ok(of_account.and_then(|grant| grant.agent_ids).is_none_or(|ids| ids.contains(&mochi)))
}

/// A person picks another model in the conversation of a mochi: only one that its settings list.
pub fn check_pick(tx: &Tx, asked: &UpdateParams) -> Result<()> {
    if asked.account_id.is_none() && asked.model.is_none() {
        return Ok(());
    }
    let Some(mochi) = super::of_thread(tx, asked.thread_id)? else { return Ok(()) };
    let thread = tx.get::<Thread>(asked.thread_id)?;
    let account = tx.get::<Account>(asked.account_id.unwrap_or(thread.account_id))?;
    let to = Selection {
        provider_id: account.provider_id,
        account_id: account.id,
        model: asked.model.clone().unwrap_or(thread.model),
        ..mochi.profile.own.selection.clone()
    };
    if !allows(tx, &mochi, &mochi.config(), &to)? {
        let name = mochi.name();
        refuse!("model: {name} runs only on the models its settings allow; change its model in its settings");
    }
    Ok(())
}

pub fn configure(tx: &mut Tx, asked: ConfigureParams) -> Result<Profile> {
    const LEAST: f64 = 0.01;
    const MOST: f64 = 10_000.0;
    let mut mochi = tx.get::<Mochi>(asked.agent_id)?;
    refuse_older(&mochi, asked.expected_revision)?;
    let before = mochi.config();
    let mut config = asked.config;
    config.default_route = runnable(tx, config.default_route, Some(&before.default_route))?;
    if config.allowed_routes.len() > ROUTES {
        refuse!("allowedRoutes: expected at most {ROUTES} routes");
    }
    if config.allowed_routes.iter().map(|route| &route.id).collect::<HashSet<_>>().len() != config.allowed_routes.len()
    {
        refuse!("allowedRoutes: route ids must be unique");
    }
    for route in &config.allowed_routes {
        let selection = Selection {
            provider_id: route.provider_id.clone(),
            account_id: route.account_id,
            model: Some(route.model.clone()),
            effort: route.effort.clone(),
            permission_mode: config.default_route.permission_mode,
        };
        if !is_granted(tx, mochi.profile.id, &selection)? {
            refuse!("route.accountId: account is not granted to this mochi");
        }
        if !before.allowed_routes.contains(route) {
            runnable(tx, selection, None)?;
        }
    }
    if !allows(tx, &mochi, &config, &config.default_route)? {
        refuse!("defaultRoute: default model must be in allowedRoutes");
    }
    if config.daily_budget_usd.is_some_and(|budget| !(LEAST..=MOST).contains(&budget)) {
        refuse!("dailyBudgetUsd: expected dollars a day from {LEAST} to {MOST}, or null for no cap");
    }
    config.daily_budget_usd = config.daily_budget_usd.map(|budget| (budget * 100.0).round() / 100.0);
    config.auto_memory = Some(config.auto_memory != Some(false));
    config.nightly_tidy = config.nightly_tidy.or(before.nightly_tidy);
    config.event_wakes = config.event_wakes.or(before.event_wakes);
    config.add_projects = config.add_projects.or(before.add_projects);
    team::configure(tx, mochi.thread(), config.subagents.clone())?;
    let own = Draft { selection: config.default_route.clone(), ..mochi.profile.own.clone() };
    mochi.config = Some(config);
    rewrite(tx, mochi, own)
}

pub fn set_limits(tx: &mut Tx, limits: Limits) -> Result<Limits> {
    let household = household(tx)?;
    put_household(tx, &super::Household { limits, ..household })?;
    wakes::consider_all(tx)?;
    Ok(limits)
}

pub fn set_grants(tx: &mut Tx, asked: GrantsParams) -> Result<Vec<Grant>> {
    let grants = asked.grants;
    if grants.len() > GRANTS {
        refuse!("grants: expected at most {GRANTS} account grants");
    }
    if grants.iter().map(|grant| grant.account_id).collect::<HashSet<_>>().len() != grants.len() {
        refuse!("grants: account ids must be unique");
    }
    for grant in &grants {
        tx.get::<Account>(grant.account_id)?;
        for id in grant.agent_ids.iter().flatten() {
            tx.get::<Mochi>(*id)?;
        }
    }
    let household = household(tx)?;
    put_household(tx, &super::Household { grants: grants.clone(), ..household })?;
    Ok(grants)
}
