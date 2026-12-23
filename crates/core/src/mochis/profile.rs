//! What a person says of a mochi: who it is, what it runs on, what it may spend.

use super::{
    Mochi, household, mail, pass, pictures, put_household, routines, settings, tidy, triggers, wakes, words::text,
};
use crate::{
    error::{Error, Result, refuse},
    providers::models,
    store::{Db, Tx},
    team, threads, turns,
};
use api::{
    AccountId, MochiId, MochiSessionId, ThreadId,
    accounts::Account,
    mochis::{
        Config, ConfigureParams, Draft, Grant, GrantsParams, Limits, Notify, Opened, Profile, Rights, SaveParams,
        Selection, Session, Standing,
    },
    providers::Model,
    threads::{ArchiveParams, PermissionMode, Thread, TitleSource, UpdateParams},
    turns::Operation,
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const INTRODUCE: &str = "You were just created. Introduce yourself to the user in two sentences. Read your instructions and create the routines they call for (for example \"check every day\" means a daily routine, with `boite mochi schedule`; one that only watches for something gets a \"check\"). For projects named in your instructions, brain or the user's request only, review the last four weeks of work: their threads (`boite threads`), pull requests and CI; check that something is still open before you call it open. Propose one to three routines that would save the user time, one line each, and create none of them until the user says which. End with what you will do and when.";
const INSTRUCTIONS_CHANGED: &str = "The user changed your instructions. Check that your routines still match them (`boite mochi routines`, `boite mochi schedule`, `boite mochi unschedule`) and tell the user in one or two lines what changes for them.";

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
    let config = before.config.clone();
    rewrite(tx, before, draft, config)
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

pub fn checked(tx: &Tx, draft: Draft, before: Option<&Mochi>) -> Result<Draft> {
    let before = before.map(|mochi| &mochi.profile.own);
    let avatar = text("avatar", &draft.avatar, 40, false)?;
    if avatar.starts_with("img:")
        && before.is_none_or(|before| before.avatar != avatar)
        && !pictures::has(tx.app, &avatar)
    {
        refuse!("avatar: {avatar} is no picture this machine holds; import it with agents.picture.put first");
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
        pinned: draft.pinned.filter(|pinned| *pinned),
        notify: draft.notify.filter(|notify| *notify != Notify::WhenNeeded),
        rights: rights(draft.rights)?,
        ..draft
    })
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

/// What a mochi runs on, of what the agents of this machine have.
pub fn on(chosen: team::Chosen, permission_mode: PermissionMode) -> Selection {
    let team::Chosen { provider_id, account_id, model, effort, .. } = chosen;
    Selection { provider_id, account_id, model, effort, permission_mode }
}

/// Has one that is awake say who it is, before anything else is said.
fn introduce(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    let began = "SELECT 1 FROM turns WHERE thread = ?1 LIMIT 1";
    if mochi.profile.own.status == Standing::Active && tx.one::<i64>(began, [mochi.thread()])?.is_none() {
        turns::go_on(tx, mochi.thread(), Operation::Event, INTRODUCE.into(), "Just created")?;
    }
    Ok(())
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
    tidy::arm(tx)?;
    introduce(tx, &mochi)?;
    Ok(mochi)
}

/// Its conversation, empty, where it works in a folder of its own.
pub fn begin(tx: &mut Tx, mochi: &mut Mochi) -> Result<()> {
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
pub fn rewrite(tx: &mut Tx, mut mochi: Mochi, own: Draft, config: Option<Config>) -> Result<Profile> {
    if let Some(config) = config.as_ref().filter(|config| mochi.config.as_ref() != Some(config)) {
        team::configure(tx, mochi.thread(), config.subagents.clone())?;
    }
    mochi.config = config;
    let before = std::mem::replace(&mut mochi.profile.own, own);
    mochi.profile.revision += 1;
    mochi.profile.updated_at = tx.now;
    tx.put(&mochi)?;
    settings::changed(tx, mochi.profile.id)?;
    tx.then(triggers::files::follow);
    for mailbox in mail::of(tx, mochi.profile.id)? {
        mail::soon(tx, &mailbox)?;
    }
    let (own, thread_id) = (&mochi.profile.own, mochi.thread());
    let Some(thread) = tx.find::<Thread>(thread_id)? else { return Ok(mochi.profile) };
    if own.status != Standing::Active {
        pass::halt(tx, Some(mochi.profile.id))?;
    }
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
            require_saved_session: false,
            expected_selection_version: None,
            model: moves.as_ref().map(|to| to.model.clone()),
            effort: moves.as_ref().map(|to| to.effort.clone()),
            speed: None,
            permission_mode: moves.as_ref().map(|to| to.permission_mode),
        };
        threads::update(tx, change)?;
    }
    if before.status != Standing::Active {
        introduce(tx, &mochi)?;
    }
    if own.instructions != before.instructions && !archived {
        turns::go_on(tx, thread_id, Operation::Event, INSTRUCTIONS_CHANGED.into(), "Instructions changed")?;
    }
    wakes::consider(tx, mochi.profile.id)?;
    Ok(mochi.profile)
}

/// Whether one may run on a model: its account is granted, and its settings list it.
pub fn allows(db: &Db, mochi: &Mochi, config: &Config, to: &Selection) -> Result<bool> {
    // A route names no model as an empty one.
    let model = to.model.as_deref().or(config.default_route.model.as_deref()).unwrap_or_default();
    let same = |route: &api::team::Profile| {
        route.provider_id == to.provider_id && route.account_id == to.account_id && route.model == model
    };
    Ok(is_granted(db, mochi.profile.id, to)? && config.allowed_routes.iter().any(same))
}

/// Whether a mochi runs on an account, or is allowed to.
pub fn uses(db: &Db, account: AccountId) -> Result<bool> {
    let all = db.rows::<Mochi>("", [])?;
    Ok(all.iter().any(|mochi| {
        let routes =
            mochi.config.iter().flat_map(|config| config.allowed_routes.iter().chain(&config.subagents.profiles));
        mochi.profile.own.selection.account_id == account || routes.into_iter().any(|route| route.account_id == account)
    }))
}

/// An account is no more, so it is granted to nobody.
pub fn revoke(tx: &mut Tx, account: AccountId) -> Result<()> {
    let mut household = household(tx)?;
    let before = household.grants.len();
    household.grants.retain(|grant| grant.account_id != account);
    if household.grants.len() != before {
        put_household(tx, &household)?;
    }
    Ok(())
}

pub fn is_granted(db: &Db, mochi: MochiId, to: &Selection) -> Result<bool> {
    let grants = household(db)?.grants;
    let of_account = grants.into_iter().find(|grant| grant.account_id == to.account_id);
    Ok(of_account.and_then(|grant| grant.agent_ids).is_none_or(|ids| ids.contains(&mochi)))
}

/// A person picks another model in the conversation of a mochi: only one that its settings list.
pub fn check_pick(tx: &Tx, asked: &UpdateParams) -> Result<()> {
    if asked.account_id.is_none() && asked.model.is_none() {
        return Ok(());
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    let account = match asked.account_id {
        Some(account) => tx.get::<Account>(account)?,
        // The change itself says that the account was removed.
        None => match tx.find::<Account>(thread.account_id)? {
            Some(account) => account,
            None => return Ok(()),
        },
    };
    if !may_run(tx, thread.id, &account, asked.model.clone().unwrap_or(thread.model))? {
        let name = super::of_thread(tx, thread.id)?.map(|mochi| mochi.name().to_string()).unwrap_or_default();
        refuse!("model: {name} runs only on the models its settings allow; change its model in its settings");
    }
    Ok(())
}

/// Whether a conversation may run on a model of an account. Only that of a mochi has limits.
pub fn may_run(db: &Db, thread: ThreadId, account: &Account, model: Option<String>) -> Result<bool> {
    let Some(mochi) = super::of_thread(db, thread)? else { return Ok(true) };
    let to = Selection {
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        model,
        ..mochi.profile.own.selection.clone()
    };
    allows(db, &mochi, &mochi.config(), &to)
}

pub fn configure(tx: &mut Tx, asked: ConfigureParams) -> Result<Profile> {
    let mochi = tx.get::<Mochi>(asked.agent_id)?;
    refuse_older(&mochi, asked.expected_revision)?;
    let config = checked_config(tx, &mochi, asked.config)?;
    let own = Draft { selection: config.default_route.clone(), ..mochi.profile.own.clone() };
    rewrite(tx, mochi, own, Some(config))
}

/// What a person said of what one runs on and may spend, if it can be.
pub fn checked_config(tx: &Tx, mochi: &Mochi, mut config: Config) -> Result<Config> {
    const LEAST: f64 = 0.01;
    const MOST: f64 = 10_000.0;
    let before = mochi.config();
    config.default_route = runnable(tx, config.default_route, Some(&before.default_route))?;
    if config.allowed_routes.len() > ROUTES {
        refuse!("allowedRoutes: expected at most {ROUTES} routes");
    }
    if config.allowed_routes.iter().any(|route| route.name.trim().is_empty()) {
        refuse!("allowedRoutes.name: expected a name");
    }
    let ids: HashSet<_> = config.allowed_routes.iter().map(|route| &route.id).collect();
    if ids.len() != config.allowed_routes.len() {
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
    if !allows(tx, mochi, &config, &config.default_route)? {
        refuse!("defaultRoute: default model must be in allowedRoutes");
    }
    if config.daily_budget_usd.is_some_and(|budget| !(LEAST..=MOST).contains(&budget)) {
        refuse!("dailyBudgetUsd: expected dollars a day from {LEAST} to {MOST}, or null for no cap");
    }
    config.daily_budget_usd = config.daily_budget_usd.map(|budget| (budget * 100.0).round() / 100.0);
    config.auto_memory = Some(config.auto_memory != Some(false));
    config.nightly_tidy = config.nightly_tidy.or(before.nightly_tidy);
    config.add_projects = config.add_projects.or(before.add_projects);
    Ok(config)
}

pub fn set_limits(tx: &mut Tx, limits: Limits) -> Result<Limits> {
    let household = household(tx)?;
    put_household(tx, &super::Household { limits, ..household })?;
    if limits.paused {
        pass::halt(tx, None)?;
    }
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
