//! The mochis that come with Boite. There is one of a kind at most, and what it is for is Boite's to say.

use super::{Mochi, profile, words::text};
use crate::{
    accounts,
    error::{Error, Result, refuse},
    policy,
    providers::models,
    router::Ctx,
    settings,
    store::Db,
};
use api::{
    accounts::Account,
    mochis::{Builtin, Draft, EnsureParams, Profile, Selection, Standing},
    policy::Rule,
    threads::PermissionMode,
};
use serde_json::json;

fn of(db: &Db, kind: Builtin) -> Result<Vec<Mochi>> {
    Ok(super::all(db)?.into_iter().filter(|mochi| mochi.profile.builtin == Some(kind)).collect())
}

/// The one that is not put away.
pub fn living(db: &Db, kind: Builtin) -> Result<Option<Mochi>> {
    Ok(of(db, kind)?.into_iter().find(|mochi| mochi.profile.own.status != Standing::Archived))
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

pub async fn ensure(ctx: Ctx, asked: EnsureParams) -> Result<Profile> {
    let EnsureParams { kind, name, selection } = asked;
    let name = name.map(|name| text("name", &name, 100, true)).transpose()?.unwrap_or_else(|| "Operator".into());
    ctx.app.read(|view| check(view, kind))?;
    if let Some(mochi) = ctx.app.read(|view| living(view, kind))? {
        return Ok(mochi.profile);
    }
    let first = |account: &Account| Selection {
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        model: None,
        effort: None,
        permission_mode: PermissionMode::BypassPermissions,
    };
    let accounts = ctx.app.read(|view| view.rows::<Account>("ORDER BY rowid", []))?;
    let Some(selection) = selection.or_else(|| accounts::first_choice(&accounts).map(first)) else {
        refuse!("agents.builtin.ensure: no signed-in account on this machine can run the contacts mochi")
    };
    let provider = ctx.app.providers.get(&selection.provider_id)?;
    let account = ctx.app.read(|view| view.get::<Account>(selection.account_id))?;
    if selection.model.is_none() && ctx.app.read(|view| models::offered(view, &provider, account.id))?.is_none() {
        models::read(ctx.app, account, false).await?;
    }
    let draft = Draft {
        name,
        domain: "Boite's switchboard: carries every request between this owner's agents and their contacts' Boites, puts the right threads in touch and watches what comes in.".into(),
        instructions: include_str!("operator.md").into(),
        avatar: "bot:c.1.4.2.11.1.1.0".into(),
        selection,
        status: Standing::Active,
        pinned: None,
        notify: None,
        watch_minutes: None,
        rights: None,
    };
    ctx.app.write_for(ctx.caller, Some(ctx.client), |tx| Ok(profile::born(tx, draft, Some(kind))?.profile))
}
