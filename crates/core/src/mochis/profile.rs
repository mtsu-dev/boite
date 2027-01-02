//! What a person says of a mochi: who it is, what it runs on, what it may spend.

use super::{
    Mochi,
    allowed::{allows, enforce, is_granted},
    builtin,
    facts::{self, Asked},
    household, mail, pass, pictures, put_household, routines, settings, tidy, triggers, wakes,
    words::text,
};
use crate::{
    error::{Error, Result, refuse},
    providers::models,
    store::{Db, Tx},
    team, threads,
};
use api::{
    MochiId, MochiSessionId, ThreadId,
    accounts::Account,
    mochis::{
        Builtin, Config, ConfigureParams, Draft, Grant, GrantsParams, Limits, Notify, Opened, Profile, Rights,
        SaveParams, Selection, Session, Standing,
    },
    providers::{Model, resolve},
    team::Profile as Route,
    threads::{ArchiveParams, PermissionMode, Thread, TitleSource, UpdateParams},
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const INTRODUCE: &str = "You were just created. Introduce yourself to the user in two sentences. Read your instructions and create the routines they call for (for example \"check every day\" means a daily routine, with `boite mochi schedule`; one that only watches for something gets a \"check\"). For projects named in your instructions, brain or the user's request only, review the last four weeks of work: their threads (`boite threads`), pull requests and CI; check that something is still open before you call it open. Propose one to three routines that would save the user time, one line each, and create none of them until the user says which. End with what you will do and when.";
const INSTRUCTIONS_CHANGED: &str = "The user changed your instructions. Check that your routines still match them (`boite mochi routines`, `boite mochi schedule`, `boite mochi unschedule`) and tell the user in one or two lines what changes for them.";

const NAME: usize = 100;
const ROUTES: usize = 32;
const GRANTS: usize = 200;
/// The lines of a list of rights.
pub const RIGHTS: usize = 8;
/// The dollars a day that a budget may be, and the least of them.
pub const BUDGET: f64 = 10_000.0;
const LEAST: f64 = 0.01;

pub fn save(tx: &mut Tx, asked: SaveParams) -> Result<Profile> {
    let Some(id) = asked.id else {
        let draft = read(json!({ "status": "active", "rights": first_rights() }), asked.value)?;
        refuse_taken(tx, &draft.name, &[])?;
        return Ok(born(tx, draft, None)?.profile);
    };
    let before = tx.get::<Mochi>(id)?;
    let Some(seen) = asked.expected_revision else {
        return Err(Error::Invalid("expectedRevision: expected the revision that was read".into()));
    };
    change(tx, before, seen, asked.value)
}

/// Some fields of a mochi are no longer what they were.
pub fn change(tx: &mut Tx, before: Mochi, seen: u64, given: Map<String, Value>) -> Result<Profile> {
    let draft = read(api::to_value(&before.profile.own)?, given)?;
    refuse_older(&before, seen)?;
    builtin::refuse_words(&before, &draft)?;
    let draft = checked(tx, draft, Some(&before))?;
    let own = &before.profile.own;
    let comes_back = own.status == Standing::Archived && draft.status != Standing::Archived;
    let is_renamed = own.name.to_lowercase() != draft.name.to_lowercase() && draft.status != Standing::Archived;
    if comes_back || is_renamed {
        refuse_taken(tx, &draft.name, &[before.profile.id])?;
    }
    if let Some(config) = &before.config
        && draft.selection != before.profile.own.selection
        && !allows(tx, &before, config, &draft.selection)?
    {
        refuse!("selection.model: default model must be allowed by this agent policy");
    }
    let config = before.config.clone();
    rewrite(tx, before, draft, config)
}

/// One of Boite's own that the group has no use for: nobody else puts away such a one.
pub fn archive(tx: &mut Tx, id: MochiId, seen: Option<u64>) -> Result<Profile> {
    let mochi = tx.get::<Mochi>(id)?;
    seen.map_or(Ok(()), |seen| refuse_older(&mochi, seen))?;
    let own = Draft { status: Standing::Archived, ..mochi.profile.own.clone() };
    let config = mochi.own_config();
    rewrite(tx, mochi, own, config)
}

/// The mochi that has this name, in whatever capitals, but for these and those that were put away.
pub fn named(db: &Db, name: &str, but: &[MochiId]) -> Result<Option<Mochi>> {
    let name = name.trim().to_lowercase();
    let is_it = |mochi: &Mochi| {
        let Profile { id, own, .. } = &mochi.profile;
        !but.contains(id) && own.status != Standing::Archived && own.name.to_lowercase() == name
    };
    Ok(super::all(db)?.into_iter().find(is_it))
}

/// The same for one that comes back.
pub fn refuse_taken(db: &Db, name: &str, but: &[MochiId]) -> Result<()> {
    if let Some(other) = named(db, name, but)? {
        let name = other.name();
        refuse!(
            { "says": "mochi-name", "name": name, "field": "name" },
            "Another mochi is already named {name}. Choose another name, or rename that one first."
        );
    }
    Ok(())
}

/// The name of one that comes without a person to choose another: with a number after it where it is taken.
pub fn free_name(db: &Db, name: &str, id: Option<MochiId>) -> Result<String> {
    let (mut free, start) = (name.to_string(), name.chars().take(NAME - 4).collect::<String>());
    let mut number = 1;
    while named(db, &free, id.as_slice())?.is_some() {
        number += 1;
        free = format!("{} {number}", start.trim_end());
    }
    Ok(free)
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
    api::from_value(&Value::Object(fields)).map_err(|error| Error::Invalid(format!("value: {error}")))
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

pub fn is_budget(dollars: f64) -> bool {
    (LEAST..=BUDGET).contains(&dollars)
}

pub fn is_watch(minutes: u32) -> bool {
    (5..=1440).contains(&minutes)
}

pub fn checked(tx: &Tx, draft: Draft, before: Option<&Mochi>) -> Result<Draft> {
    let before = before.map(|mochi| &mochi.profile.own);
    let avatar = text("avatar", &draft.avatar, 40, false)?;
    if avatar.starts_with("img:")
        && before.is_none_or(|before| before.avatar != avatar)
        && !pictures::has(tx.app, &avatar)
    {
        let why = format!("avatar: {avatar} is no picture this machine holds; import it with agents.picture.put first");
        return Err(Error::Because(why, json!({ "field": "avatar" })));
    }
    if draft.watch_minutes.is_some_and(|minutes| !is_watch(minutes)) {
        refuse!("watchMinutes: expected 5 to 1440 minutes, or null");
    }
    Ok(Draft {
        name: text("name", &draft.name, NAME, true)?,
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
    let tidy = |lines: Vec<String>| {
        let mut kept: Vec<String> = vec![];
        for line in lines {
            let line = text("rights", &line, 120, true)?;
            if !kept.iter().any(|other| other.eq_ignore_ascii_case(&line)) {
                kept.push(line);
            }
        }
        if kept.len() > RIGHTS {
            refuse!("rights: expected at most {RIGHTS} lines in each list");
        }
        Ok(kept)
    };
    let Some(Rights { alone, ask, never }) = rights else { return Ok(None) };
    let rights = Rights { alone: tidy(alone)?, ask: tidy(ask)?, never: tidy(never)? };
    Ok(Some(rights).filter(|rights| *rights != Rights::default()))
}

/// A model its account offers. One that a mochi already runs on is kept, whatever became of it, without its level too.
fn runnable(tx: &Tx, wanted: Selection, before: Option<&Selection>) -> Result<Selection> {
    let is_kept = |before: &Selection| {
        let Selection { permission_mode, effort, .. } = wanted.clone();
        wanted == Selection { permission_mode, effort: effort.and(before.effort.clone()), ..before.clone() }
    };
    if before.is_some_and(is_kept) {
        return Ok(wanted);
    }
    let provider = tx.app.providers.get(&wanted.provider_id)?;
    let account = tx.get::<Account>(wanted.account_id)?;
    if account.provider_id != provider.id {
        refuse!(
            { "says": "account-provider", "account": account.label, "name": provider.name },
            "The account {} is not one of {}.",
            account.label, provider.name
        );
    }
    let Some(offered) = models::offered(tx, &provider, account.id)? else { return Ok(wanted) };
    let found = match &wanted.model {
        Some(id) => resolve(&offered, id),
        None => offered.iter().find(|model| model.default).or(offered.first()).map(|model| (model, None)),
    };
    let Some((Model { id, effort, .. }, alias)) = found else {
        let known = offered.iter().map(|model| model.id.as_str()).collect::<Vec<_>>().join(", ");
        refuse!("selection.model: {} offers {known}", provider.name);
    };
    let levels = effort.iter().flat_map(|known| &known.levels).map(|level| &*level.id).collect::<Vec<_>>();
    // Its other name may say how hard it thinks.
    let level = wanted.effort.clone().or_else(|| alias?.effort.clone());
    if let Some(effort) = &level
        && !levels.contains(&effort.as_str())
    {
        let why = format!("selection.effort: {id} does not offer this reasoning effort");
        return Err(Error::Because(why, json!({ "model": id, "effort": effort, "expected": levels })));
    }
    Ok(Selection { model: Some(id.clone()), effort: level, ..wanted })
}

/// What a mochi runs on, of what the agents of this machine have.
pub fn on(chosen: team::Chosen, permission_mode: PermissionMode) -> Selection {
    let team::Chosen { provider_id, account_id, model, effort, .. } = chosen;
    Selection { provider_id, account_id, model, effort, permission_mode }
}

/// Has one say who it is, before anything else is said and once it is awake.
fn introduce(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    let began = "SELECT 1 FROM turns WHERE thread = ?1 LIMIT 1";
    if tx.one::<i64>(began, [mochi.thread()])?.is_some() {
        return Ok(());
    }
    facts::ask(tx, mochi.profile.id, Asked::Introduce, INTRODUCE)
}

/// A new one, in a conversation where it introduces itself.
pub fn born(tx: &mut Tx, draft: Draft, builtin: Option<Builtin>) -> Result<Mochi> {
    let own = checked(tx, draft, None)?;
    let (id, now) = (MochiId::new(), tx.now);
    let brain = super::folder::place(tx, id, &own.name)?;
    super::folder::create(&brain)?;
    let mut mochi = Mochi {
        profile: Profile { id, revision: 1, created_at: now, updated_at: now, builtin, own },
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
    if builtin.is_none() {
        routines::morning(tx, id, None)?;
    }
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
    let other = config.as_ref().filter(|config| mochi.config.as_ref() != Some(config));
    if let Some(config) = other {
        team::configure(tx, mochi.thread(), config.subagents.clone())?;
    }
    let is_other = other.is_some();
    mochi.config = config;
    let before = std::mem::replace(&mut mochi.profile.own, own);
    mochi.profile.revision += 1;
    mochi.profile.updated_at = tx.now;
    tx.put(&mochi)?;
    settings::changed(tx, mochi.profile.id)?;
    if is_other {
        enforce(tx, &mochi)?;
    }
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
    if before.status != Standing::Active && own.status == Standing::Active {
        introduce(tx, &mochi)?;
    }
    if own.instructions != before.instructions && !archived {
        facts::ask(tx, mochi.profile.id, Asked::Instructions, INSTRUCTIONS_CHANGED)?;
    }
    wakes::consider(tx, mochi.profile.id)?;
    Ok(mochi.profile)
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
    let before = mochi.config();
    config.default_route = runnable(tx, config.default_route, Some(&before.default_route))?;
    if config.allowed_routes.len() > ROUTES {
        refuse!("allowedRoutes: expected at most {ROUTES} routes");
    }
    let ids: HashSet<_> = config.allowed_routes.iter().map(|route| &route.id).collect();
    if ids.len() != config.allowed_routes.len() {
        refuse!("allowedRoutes: route ids must be unique");
    }
    let on = |route: &Route| Selection {
        provider_id: route.provider_id.clone(),
        account_id: route.account_id,
        model: Some(route.model.clone()),
        effort: route.effort.clone(),
        permission_mode: config.default_route.permission_mode,
    };
    for route in &mut config.allowed_routes {
        route.name = text("route.name", &route.name, 100, true)?;
        if !is_granted(tx, mochi.profile.id, route.account_id)? {
            refuse!("route.accountId: account is not granted to this mochi");
        }
        let kept = before.allowed_routes.iter().find(|kept| kept.id == route.id).map(on);
        let Selection { model, effort, .. } = runnable(tx, on(route), kept.as_ref())?;
        (route.model, route.effort) = (model.unwrap_or_default(), effort);
    }
    if !allows(tx, mochi, &config, &config.default_route)? {
        refuse!("defaultRoute: default model must be in allowedRoutes");
    }
    if config.daily_budget_usd.is_some_and(|budget| !is_budget(budget)) {
        refuse!("dailyBudgetUsd: expected dollars a day from {LEAST} to {BUDGET}, or null for no cap");
    }
    config.daily_budget_usd = config.daily_budget_usd.map(|budget| (budget * 100.0).round() / 100.0);
    config.auto_memory = Some(config.auto_memory != Some(false));
    config.nightly_tidy = config.nightly_tidy.or(before.nightly_tidy);
    config.add_projects = config.add_projects.or(before.add_projects).filter(|_| mochi.profile.builtin.is_none());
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
    super::all(tx)?.iter().try_for_each(|mochi| enforce(tx, mochi))?;
    wakes::consider_all(tx)?;
    Ok(grants)
}
