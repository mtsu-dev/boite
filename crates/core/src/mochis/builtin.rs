//! The mochis that come with Boite. There is one of a kind at most, and what it is for is Boite's to say: each version
//! writes its own words over those of the one before.

use super::{
    Mochi, away,
    facts::{self, Asked},
    folder::{self, FIRST_INSTRUCTIONS, INSTRUCTIONS, MEMORY},
    profile,
    words::text,
};
use crate::{
    App, accounts,
    contacts::machines,
    error::{Error, Result, log, refuse},
    group, policy,
    providers::models,
    router::Ctx,
    settings,
    store::{Db, Tx, View},
    threads,
};
use api::{
    accounts::Account,
    mochis::{Builtin, Draft, EnsureParams, Profile, ResetParams, SaveParams, Selection, Standing},
    policy::Rule,
    threads::{ArchiveParams, PermissionMode, Thread},
};
use serde_json::json;

/// What Boite says of one.
struct Words {
    name: &'static str,
    avatar: &'static str,
    domain: &'static str,
    instructions: &'static str,
}

fn words(kind: Builtin) -> Words {
    match kind {
        Builtin::Contacts => Words {
            name: "Operator",
            // The one with a headset.
            avatar: "bot:c.1.4.2.11.1.1.0",
            domain: "Boite's switchboard: carries every request between this owner's agents and their contacts' Boites, puts the right threads in touch and watches what comes in.",
            instructions: include_str!("operator.md"),
        },
    }
}

fn of(db: &Db, kind: Builtin) -> Result<Vec<Mochi>> {
    Ok(super::all(db)?.into_iter().filter(|mochi| mochi.profile.builtin == Some(kind)).collect())
}

/// The one that is not put away.
pub fn living(db: &Db, kind: Builtin) -> Result<Option<Mochi>> {
    Ok(of(db, kind)?.into_iter().find(|mochi| mochi.profile.own.status != Standing::Archived))
}

/// The one that speaks with other people for its person.
pub fn operator(db: &Db) -> Result<Option<Mochi>> {
    living(db, Builtin::Contacts)
}

/// One that comes in is put away where one of its kind is there already.
pub fn beside(db: &Db, mut newcomer: Profile) -> Result<Profile> {
    if let Some(kind) = newcomer.builtin
        && living(db, kind)?.is_some_and(|mochi| mochi.profile.id != newcomer.id)
    {
        newcomer.own.status = Standing::Archived;
    }
    Ok(newcomer)
}

/// Of the same kind there is one, wherever the second comes from.
pub fn refuse_second(db: &Db, kind: Builtin) -> Result<()> {
    let Some(_) = living(db, kind)? else { return Ok(()) };
    let here = group::own_name();
    let Builtin::Contacts = kind;
    refuse!(
        "{here} already has its own contacts mochi; reset or pause one of them, a machine runs one of each built-in mochi"
    )
}

/// The domain and the instructions that this version gives one.
pub fn said(kind: Builtin) -> (String, String) {
    let Words { domain, instructions, .. } = words(kind);
    (domain.into(), instructions.into())
}

/// What it does is of no use where that is off.
fn check(db: &Db, kind: Builtin) -> Result<()> {
    let Builtin::Contacts = kind;
    policy::check(Rule::NetworkContacts)?;
    if !settings::settings(db)?.contacts {
        let why = "contacts are off on this machine (Settings > Experiments in Nightly and Dev builds); ask the owner to turn them on with: boite settings request contacts true --why \"<reason>\"";
        return Err(Error::Because(why.into(), json!({ "reason": "contacts-off" })));
    }
    Ok(())
}

/// What its person changes is not what Boite says.
pub fn refuse_words(mochi: &Mochi, own: &Draft) -> Result<()> {
    let before = &mochi.profile.own;
    if mochi.profile.builtin.is_none() {
        return Ok(());
    }
    let (field, why) = if own.domain != before.domain {
        ("domain", "domain: a built-in mochi's domain is Boite's; reset it instead")
    } else if own.instructions != before.instructions {
        ("instructions", "instructions: a built-in mochi's instructions are Boite's; reset it instead")
    } else if own.status == Standing::Archived && before.status != Standing::Archived {
        ("status", "status: a built-in mochi is never archived; pause or reset it")
    } else {
        return Ok(());
    };
    Err(Error::Because(why.into(), json!({ "field": field })))
}

/// What one runs on when nobody says it: the usual model of an account that is signed in, free to act.
async fn route(app: &'static App, asked: Option<Selection>, method: &str) -> Result<Selection> {
    let usual = |view: &View| {
        let accounts = view.rows::<Account>("ORDER BY rowid", [])?;
        let can = |account: &&Account| {
            app.providers.get(&account.provider_id).is_ok_and(|provider| provider.runnable().is_ok())
        };
        Ok(accounts::first_choice(accounts.iter().filter(can)).cloned())
    };
    let selection = match asked {
        Some(selection) => selection,
        None => match app.read(usual)? {
            Some(account) => Selection {
                provider_id: account.provider_id,
                account_id: account.id,
                model: None,
                effort: None,
                permission_mode: PermissionMode::BypassPermissions,
            },
            None => refuse!(
                { "says": "contacts-nobody" },
                "agents.builtin.{method}: no signed-in account on this machine can run the contacts mochi; sign in to a provider in Settings, then turn it on again"
            ),
        },
    };
    let provider = app.providers.get(&selection.provider_id)?;
    let account = app.read(|view| view.get::<Account>(selection.account_id))?;
    // Its first model is known once its agent has said which it has.
    if selection.model.is_none() && app.read(|view| models::offered(view, &provider, account.id))?.is_none() {
        models::read(app, account, false).await?;
    }
    Ok(selection)
}

/// What a person says of a mochi. One that comes with Boite is put away only where another machine of the group has one.
pub async fn save(ctx: Ctx, asked: SaveParams) -> Result<Profile> {
    let goes = |view: &View| {
        let Some(id) = asked.id.filter(|_| asked.value.get("status") == Some(&json!("archived"))) else {
            return Ok(None);
        };
        let has_others = group::roster(view)?.is_some();
        let Some(Mochi { profile, .. }) = view.find::<Mochi>(id)?.filter(|_| has_others) else { return Ok(None) };
        Ok(profile.builtin.filter(|_| profile.own.status != Standing::Archived).map(|_| id))
    };
    match ctx.app.read(goes)? {
        Some(id) => machines::put_away(ctx, id, asked.expected_revision).await,
        None => ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| profile::save(tx, asked)),
    }
}

/// Refuses to bring one back that was put away because another machine has the one of the group.
async fn refuse_elsewhere(app: &'static App, kind: Builtin) -> Result<()> {
    let was_put_away = |view: &View| {
        Ok(!of(view, kind)?.is_empty() && living(view, kind)?.is_none() && group::roster(view)?.is_some())
    };
    let Builtin::Contacts = kind;
    if app.read(was_put_away)?
        && let Some(machine) = machines::elsewhere(app).await?
    {
        refuse!(
            { "says": "contacts-elsewhere", "machine": machine, "field": "kind", "expected": "a machine of the group with no Contacts mochi elsewhere" },
            "agents.builtin.ensure: {machine} runs the group's Contacts mochi; the copy here stays archived"
        );
    }
    Ok(())
}

pub async fn ensure(ctx: Ctx, asked: EnsureParams) -> Result<Profile> {
    let EnsureParams { kind, name, selection } = asked;
    let name = name.map(|name| text("name", &name, 100, true)).transpose()?;
    let is_new = ctx.app.read(|view| check(view, kind).and_then(|()| Ok(of(view, kind)?.is_empty())))?;
    refuse_elsewhere(ctx.app, kind).await?;
    let selection = if is_new { Some(route(ctx.app, selection, "ensure").await?) } else { None };
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        check(tx, kind)?;
        if let Some(mochi) = living(tx, kind)? {
            profile::open(tx, mochi.profile.id)?;
            return Ok(mochi.profile);
        }
        // One that an older Boite put away.
        if let Some(mochi) = of(tx, kind)?.pop() {
            let name = profile::free_name(tx, mochi.name(), Some(mochi.profile.id))?;
            let own = Draft { status: Standing::Active, name, ..mochi.profile.own.clone() };
            let config = mochi.own_config();
            return profile::rewrite(tx, mochi, own, config);
        }
        let Some(selection) = selection else { refuse!("Turn it on again.") };
        let name = profile::free_name(tx, name.as_deref().unwrap_or(words(kind).name), None)?;
        Ok(profile::born(tx, draft(kind, name, selection), Some(kind))?.profile)
    })
}

fn draft(kind: Builtin, name: String, selection: Selection) -> Draft {
    let Words { avatar, domain, instructions, .. } = words(kind);
    Draft {
        name,
        domain: domain.into(),
        instructions: instructions.into(),
        avatar: avatar.into(),
        selection,
        status: Standing::Active,
        pinned: None,
        notify: None,
        watch_minutes: None,
        rights: None,
    }
}

pub async fn reset(ctx: Ctx, asked: ResetParams) -> Result<Profile> {
    let ResetParams { agent_id: id, name, selection } = asked;
    let name = name.map(|name| text("name", &name, 100, true)).transpose()?;
    let kind = |db: &Db| {
        let Profile { builtin, own, .. } = db.get::<Mochi>(id)?.profile;
        let Some(kind) = builtin else {
            refuse!("agents.builtin.reset: {} is no built-in mochi; edit or archive it in its settings", own.name)
        };
        check(db, kind).map(|()| kind)
    };
    ctx.app.read(|view| kind(view))?;
    let selection = route(ctx.app, selection, "reset").await?;
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| {
        let kind = kind(tx)?;
        let name = profile::free_name(tx, name.as_deref().unwrap_or(words(kind).name), Some(id))?;
        again(tx, tx.get(id)?, draft(kind, name, selection))
    })
}

/// It keeps who it is and what waits for it, and nothing else.
fn again(tx: &mut Tx, mut mochi: Mochi, own: Draft) -> Result<Profile> {
    let id = mochi.profile.id;
    let own = Draft { pinned: mochi.profile.own.pinned, ..profile::checked(tx, own, Some(&mochi))? };
    away::forget_wakers(tx, id)?;
    for (file, text) in [(INSTRUCTIONS, FIRST_INSTRUCTIONS), (MEMORY, "")] {
        folder::write(tx, &mochi, file, text)?;
    }
    let before = mochi.thread();
    mochi.profile.own.name.clone_from(&own.name);
    mochi.profile.own.selection.clone_from(&own.selection);
    mochi.session.revision += 1;
    mochi.session.updated_at = tx.now;
    profile::begin(tx, &mut mochi)?;
    if tx.find::<Thread>(before)?.is_some_and(|thread| !thread.archived) {
        threads::archive(tx, ArchiveParams { thread_id: before, archived: Some(true), only_if_idle: false })?;
    }
    let saved = profile::rewrite(tx, tx.get(id)?, own, None)?;
    facts::ask(tx, id, Asked::Reset, profile::INTRODUCE)?;
    Ok(saved)
}

/// The core starts: they say what this version has them say. Nothing wakes them for it.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| {
        for mut mochi in super::all(tx)? {
            let Some(kind) = mochi.profile.builtin else { continue };
            let Words { domain, instructions, .. } = words(kind);
            let own = &mut mochi.profile.own;
            if own.domain == domain && own.instructions == instructions {
                continue;
            }
            (own.domain, own.instructions) = (domain.into(), instructions.into());
            log!(Info, "{}: the instructions of this version of Boite", own.name);
            mochi.profile.revision += 1;
            mochi.profile.updated_at = tx.now;
            tx.put(&mochi)?;
        }
        Ok(())
    })
}
