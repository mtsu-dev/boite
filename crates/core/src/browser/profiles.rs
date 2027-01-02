//! The profiles of the browser: each keeps its own cookies and sign-ins, so that an agent can have two accounts of a
//! site. The person names them in the settings, or an agent does.

use super::limits;
use crate::{
    App,
    error::{Error, Result, log, refuse},
    router::Ctx,
    server::machine_name,
    settings::{self, settings},
    store::Tx,
    token,
};
use api::{
    browser::{ImportCookiesParams, Imported, ImportedProfile},
    settings::{BrowserUserAgent, Engine, Settings, UserAgentMode},
};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
};

pub const DEFAULT: &str = "default";
/// Keeps nothing once its tabs are closed.
pub const PRIVATE: &str = "private";
const MOST: usize = 32;

/// All of them, by id: the one everybody has, those of the settings and the one that keeps nothing.
fn all(settings: &Settings) -> Vec<(String, String)> {
    let named = settings.browser_profiles.0.iter().map(|profile| (profile.id.0.clone(), profile.name.0.clone()));
    let ours = |id: &str, name: &str| (id.to_string(), name.to_string());
    [ours(DEFAULT, "Default")].into_iter().chain(named).chain([ours(PRIVATE, "Private")]).collect()
}

pub fn names(app: &'static App) -> HashMap<String, String> {
    app.read(|view| settings(view)).map(|settings| all(&settings).into_iter().collect()).unwrap_or_default()
}

pub fn default(app: &'static App) -> Result<String> {
    Ok(app.read(|view| settings(view))?.browser_default_profile.0)
}

/// By its id, else by its name.
fn find_in(settings: &Settings, wanted: &str) -> Option<String> {
    let wanted = wanted.trim().to_lowercase();
    let all = all(settings);
    let by_name = || all.iter().find(|(_, name)| name.to_lowercase() == wanted);
    all.iter().find(|(id, _)| *id == wanted).or_else(by_name).map(|(id, _)| id.clone())
}

pub fn find(app: &'static App, wanted: &str) -> Result<String> {
    let found = find_in(&app.read(|view| settings(view))?, wanted);
    found.ok_or_else(|| Error::Refused(format!("no browser profile is named {wanted}; browser profiles lists them")))
}

pub fn list(app: &'static App) -> Result<Value> {
    let default = default(app)?;
    let all = all(&app.read(|view| settings(view))?);
    let told = all.iter().map(|(id, name)| json!({ "id": id, "name": name, "kept": id != PRIVATE }));
    Ok(json!({ "machine": machine_name(), "default": default, "profiles": told.collect::<Vec<_>>() }))
}

pub fn add(app: &'static App, name: &str) -> Result<Value> {
    let name = name.trim();
    app.write(|tx| {
        let settings = settings(tx)?;
        let mut known = settings.browser_profiles.0.iter();
        if let Some(known) = known.find(|known| known.name.0.to_lowercase() == name.to_lowercase()) {
            return Ok(json!({ "id": known.id, "name": known.name, "created": false }));
        }
        // An id is looked for before a name: this one would open the other.
        if find_in(&settings, name).is_some() {
            refuse!(
                { "says": "profile-id", "name": name },
                "a browser profile already uses {name} as its id; pick another name"
            );
        }
        let id = format!("p-{}", &token::hash(token::new())[..12]);
        keep(tx, &settings, &id, name)?;
        Ok(json!({ "id": id, "name": name, "created": true }))
    })
}

fn keep(tx: &mut Tx, settings: &Settings, id: &str, name: &str) -> Result<()> {
    if settings.browser_profiles.0.len() >= MOST {
        refuse!(
            { "says": "profiles-full", "max": MOST },
            "this machine already has {MOST} browser profiles; the owner removes one in Settings"
        );
    }
    let mut profiles = json!(settings.browser_profiles);
    profiles.as_array_mut().expect("a list").push(json!({ "id": id, "name": name }));
    settings::set(tx, Map::from_iter([("browserProfiles".to_string(), profiles)])).map(drop)
}

/// The sign-ins of another machine's browser go into the profile that has the same id here. One that is not here yet is
/// made, by the name it has there.
pub async fn import(Ctx { app, .. }: Ctx, asked: ImportCookiesParams) -> Result<Imported> {
    let ImportCookiesParams { profile: ImportedProfile { id, name }, cookies } = asked;
    limits::check_cookies(&cookies)?;
    if id == PRIVATE {
        refuse!(
            { "says": "profile-private" },
            "a private tab keeps nothing: copy sign-ins into a named profile or the default one"
        );
    }
    if id != DEFAULT {
        limits::check_profile(&id)?;
        app.write(|tx| {
            let settings = settings(tx)?;
            if settings.browser_profiles.0.iter().any(|known| known.id.0 == id) {
                return Ok(());
            }
            let wanted = name.as_deref().map(str::trim).filter(|name| !name.is_empty()).unwrap_or(&id);
            let is_free = |name: &String| {
                settings.browser_profiles.0.iter().all(|known| known.name.0.to_lowercase() != name.to_lowercase())
            };
            let others = (2..).map(|number| format!("{wanted} {number}"));
            let name = [wanted.to_string()].into_iter().chain(others).find(is_free).expect("numbers go on");
            keep(tx, &settings, &id, &name)
        })?;
    }
    let chrome = app.chrome(&id).await?;
    let given: Vec<_> = cookies.iter().map(|cookie| json!(cookie)).collect();
    if let Err(error) = chrome.give_cookies(&given).await {
        refuse!("the browser refused these cookies: {error:#}");
    }
    app.keep_cookies(&id, &chrome).await;
    Ok(Imported { imported: cookies.len(), profile: id })
}

/// Which browser a profile lives in while the desktop app offers its own.
pub fn engine(app: &'static App, profile: &str) -> Result<Engine> {
    let settings = app.read(|view| settings(view))?;
    Ok(match profile {
        PRIVATE => Engine::App,
        DEFAULT => settings.browser_builtin_profiles.default.and_then(|own| own.engine).unwrap_or(Engine::App),
        _ => {
            let known = settings.browser_profiles.0.iter().find(|known| known.id.0 == profile);
            let plain = |known: &api::settings::BrowserProfile| known.user_agent.is_none();
            let usual = if known.is_none_or(plain) { Engine::App } else { Engine::Chrome };
            known.and_then(|known| known.engine).unwrap_or(usual)
        }
    })
}

/// The ids that the person's settings hold, those of a newer version that this one cannot read with them. `None` when
/// one cannot be told.
fn written(chosen: &Map<String, Value>) -> Option<HashSet<String>> {
    let Some(list) = chosen.get("browserProfiles") else { return Some(HashSet::new()) };
    list.as_array()?.iter().map(|profile| Some(profile["id"].as_str()?.to_string())).collect()
}

/// Deletes the folders of the profiles that nobody has any more, once their browsers ended. A core that was killed
/// leaves some, so this is done with its first browser too.
pub async fn prune(app: &'static App) -> Result<()> {
    // Read before the names: a folder made meanwhile is of a profile that is new.
    let folders: Vec<_> = fs::read_dir(app.dir.join("browser")).into_iter().flatten().flatten().collect();
    let (settings, chosen) = app.read(|view| Ok((settings(view)?, view.document(settings::DOCUMENT)?)))?;
    let Some(mut known) = written(&chosen) else {
        log!("no browser profile is cleaned up: this version cannot read which ones there are");
        return Ok(());
    };
    known.extend(all(&settings).into_iter().map(|(id, _)| id));
    let gone: Vec<_> = {
        let mut chromes = app.browsers.chromes.0.lock();
        chromes.extract_if(|profile, _| !known.contains(profile)).collect()
    };
    for (_, chrome) in gone {
        chrome.end().await;
    }
    for entry in folders {
        let name = entry.file_name().to_string_lossy().into_owned();
        // An earlier version gave each private browser a folder of its own.
        let is_private = name.strip_prefix("private-").is_some_and(|rest| rest.len() == 36);
        if !is_private && (known.contains(&name) || limits::check_profile(&name).is_err()) {
            continue;
        }
        let _turn = app.repositories.lock(entry.path()).await;
        if let Err(error) = fs::remove_dir_all(entry.path()) {
            log!("browser profile cleanup failed: {error}");
        }
    }
    Ok(())
}

/// What a profile makes of the user agent of its browser.
pub fn agent(app: &'static App, profile: &str) -> Result<impl FnOnce(String) -> String + use<>> {
    let settings = app.read(|view| settings(view))?;
    let found = settings.browser_profiles.0.iter().find(|known| known.id.0 == profile);
    let chosen = found.and_then(|profile| profile.user_agent.clone());
    Ok(|own: String| match chosen {
        Some(BrowserUserAgent { mode: UserAgentMode::Replace, value }) => value.0,
        Some(BrowserUserAgent { mode: UserAgentMode::Suffix, value }) => format!("{own} {}", value.0),
        None => own,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_profile_is_forgotten_because_it_does_not_read() {
        let kept = |chosen: Value| written(chosen.as_object().unwrap()).map(|ids| ids.len());
        assert_eq!(kept(json!({})), Some(0));
        assert_eq!(
            kept(json!({ "browserProfiles": [{ "id": "p-1" }, { "id": "p-2", "engine": "of-tomorrow" }] })),
            Some(2)
        );
        for unread in [json!("of-tomorrow"), json!([{ "id": "p-1" }, { "key": "p-2" }]), json!([{ "id": 2 }])] {
            assert_eq!(kept(json!({ "browserProfiles": unread })), None, "{unread}");
        }
    }
}
