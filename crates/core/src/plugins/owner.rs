//! What the owner changes of a plugin they have.

use super::{
    access, brings,
    choices::{self, Choices},
    disk, hold,
    hold::Act,
    pools, programs,
    programs::{Part, Status},
    settings, shown, unfit, updates,
};
use crate::{
    App, Caller,
    error::{Result, refuse},
    router::Ctx,
    store::{Document, View},
};
use api::{
    ById, Empty,
    plugins::{
        AutostartParams, CheckParams, Control, ControlParams, EnabledParams, GrantsParams, Manifest, Plugin,
        SetSettingsParams, SettingsChanged, Values,
    },
};
use futures_util::future::join_all;

pub async fn list(Ctx { app, .. }: Ctx, _: Empty) -> Result<Vec<Plugin>> {
    shown::all(app)
}

pub async fn app(Ctx { app, .. }: Ctx, asked: ControlParams) -> Result<Plugin> {
    programs::control(app, Part::App, asked).await
}

pub async fn gateway(Ctx { app, .. }: Ctx, asked: ControlParams) -> Result<Plugin> {
    programs::control(app, Part::Gateway, asked).await
}

pub async fn autostart(Ctx { app, .. }: Ctx, AutostartParams { id, autostart }: AutostartParams) -> Result<Plugin> {
    shown::known(app, &id)?;
    let plugin = shown::usable(app, &id)?;
    let (has_app, has_gateway) = (brings::has_app(&plugin.manifest), brings::has_gateway(&plugin.manifest));
    if !has_app && !has_gateway {
        refuse!(
            { "says": "plugin-startless", "id": id },
            "{id} provides no desktop app, service or gateway to start with Boite."
        );
    }
    let _held = hold::shared(app, &id)?;
    choices::change(app, &id, |chosen| {
        chosen.app.autostart = if has_app { autostart } else { chosen.app.autostart };
        chosen.gateway.autostart = if has_gateway { autostart } else { chosen.gateway.autostart };
        Ok(())
    })?;
    shown::tell(app, &id);
    shown::state(app, &id)
}

/// Off stops what it runs, closes its connections and takes away all that it brings to agents. Its files, its data and
/// its settings stay, and on starts again what was left on.
pub async fn set_enabled(Ctx { app, .. }: Ctx, EnabledParams { id, enabled }: EnabledParams) -> Result<Plugin> {
    shown::known(app, &id)?;
    if disk::look(app, &id).installed().is_none() {
        refuse!(
            { "says": "plugin-install-first", "id": id },
            "Install {id} first: only an installed plugin turns off and on."
        );
    }
    if choices::of(app, &id)?.is_off != enabled {
        return shown::state(app, &id);
    }
    {
        let _held = hold::shared(app, &id)?;
        // First, so that nothing starts meanwhile.
        choices::change(app, &id, |chosen| {
            chosen.is_off = !enabled;
            Ok(())
        })?;
        if enabled {
            programs::resume(app, &id, false)?;
        } else {
            access::revoke(app, &id);
            pools::forget(app, &id);
            tokio::join!(programs::stop(app, &id, Part::App), programs::stop(app, &id, Part::Gateway));
        }
    }
    shown::tell(app, &id);
    shown::state(app, &id)
}

pub async fn set_grants(Ctx { app, .. }: Ctx, GrantsParams { id, grants }: GrantsParams) -> Result<Plugin> {
    shown::known(app, &id)?;
    {
        let _held = hold::alone(app, &id, Act::Install, "changing its permissions")?;
        let Some(plugin) = disk::look(app, &id).installed() else {
            refuse!("{id} is not installed; its permissions are granted at install");
        };
        if plugin.manifest.schema == 1 {
            refuse!("{id} is a schema 1 plugin: its processes hold the owner token, which no grant narrows");
        }
        let ticked = choices::ticked(&grants, &plugin.manifest)?;
        choices::change(app, &id, |chosen| {
            chosen.grants = Some(ticked);
            Ok(())
        })?;
        access::regrant(app, Some(&plugin), &id)?;
        let is_running = {
            let state = app.plugins.lock();
            let one = state.programs.get(&(id.clone(), Part::App));
            one.is_some_and(|one| matches!(one.status, Status::Running | Status::Starting))
        };
        if is_running {
            programs::act(app, &id, Part::App, Control::Restart).await?;
        }
    }
    shown::tell(app, &id);
    shown::state(app, &id)
}

fn declared(app: &'static App, id: &str) -> Result<Manifest> {
    shown::known(app, id)?;
    match disk::look(app, id).installed() {
        Some(plugin) => Ok(plugin.manifest),
        None => refuse!(
            { "says": "plugin-settings-first", "id": id },
            "Install {id} first: its settings come from its manifest."
        ),
    }
}

/// A plugin reads its own without any permission, and those of no other.
pub fn settings(view: &View, ById { id }: ById) -> Result<Values> {
    if let Caller::Plugin(own) = view.caller
        && own.id != id
    {
        let granted: Vec<_> = own.granted.iter().map(|one| one.name()).collect();
        refuse!(
            { "method": "plugins.settings.get", "principal": "plugin", "permissions": granted },
            "plugins.settings.get reads only the calling plugin's own settings: id must be {}, not {id}",
            own.id
        );
    }
    Ok(Choices::of(view, id.clone())?.values(&declared(view.app, &id)?))
}

pub async fn set_settings(Ctx { app, .. }: Ctx, SetSettingsParams { id, values }: SetSettingsParams) -> Result<Plugin> {
    let manifest = declared(app, &id)?;
    {
        let _held = hold::shared(app, &id)?;
        app.write(|tx| {
            let mut chosen = Choices::of(tx, id.clone())?;
            chosen.values = settings::changed(&id, settings::declared(&manifest), &chosen.values, &values)?;
            chosen.put(tx, id.clone())?;
            let changed = SettingsChanged { id: id.clone(), values: chosen.values(&manifest) };
            tx.emit(&changed);
            tx.then(move |app| access::tell(app, &changed.id, &changed));
            Ok(())
        })?;
    }
    shown::tell(app, &id);
    shown::state(app, &id)
}

pub async fn check_updates(Ctx { app, .. }: Ctx, CheckParams { id }: CheckParams) -> Result<Vec<Plugin>> {
    let mut ids = updates::sourced();
    if let Some(id) = &id {
        ids.retain(|known| known == id);
        if ids.is_empty() {
            let all = updates::sourced();
            let all = if all.is_empty() { "none".into() } else { all.join(", ") };
            let expected = format!("a recommended plugin that names an update source: {all}");
            return Err(unfit("id", &expected, format!("plugin {id} has no update source; expected {expected}")));
        }
    }
    join_all(ids.iter().map(|id| updates::check(app, id))).await;
    ids.into_iter().map(|id| shown::state(app, id)).collect()
}
