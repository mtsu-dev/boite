//! The profiles of the browser: each keeps its own cookies and sign-ins, so that an agent can have two accounts of a
//! site. The person names them in the settings, or an agent does.

use crate::{
    App,
    error::{Result, refuse},
    settings::{self, settings},
};
use api::settings::{BrowserUserAgent, Settings, UserAgentMode};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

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
pub fn find(app: &'static App, wanted: &str) -> Result<String> {
    let all = all(&app.read(|view| settings(view))?);
    let by_id = all.iter().find(|(id, _)| id == wanted);
    let found = by_id.or_else(|| all.iter().find(|(_, name)| name.eq_ignore_ascii_case(wanted)));
    let Some((id, _)) = found else {
        let names: Vec<_> = all.iter().map(|(_, name)| name.as_str()).collect();
        refuse!("There is no browser profile {wanted:?}. There is {}.", names.join(", "));
    };
    Ok(id.clone())
}

pub fn list(app: &'static App) -> Result<Value> {
    let default = default(app)?;
    let all = all(&app.read(|view| settings(view))?);
    let told = all.iter().map(|(id, name)| json!({ "id": id, "name": name, "kept": id != PRIVATE }));
    Ok(json!({ "default": default, "profiles": told.collect::<Vec<_>>() }))
}

pub fn add(app: &'static App, name: String) -> Result<Value> {
    let name = name.trim();
    let id = format!("p-{}", String::from_utf8_lossy(&api::random::<10>("")));
    app.write(|tx| {
        let settings = settings(tx)?;
        let known = all(&settings).into_iter().find(|(_, known)| known.eq_ignore_ascii_case(name));
        if let Some((id, name)) = known {
            return Ok(json!({ "id": id, "name": name, "created": false }));
        }
        if settings.browser_profiles.0.len() >= MOST {
            refuse!("This machine has {MOST} browser profiles already. Its owner can remove one in the settings.");
        }
        let mut profiles = json!(settings.browser_profiles);
        let added = json!({ "id": id, "name": name });
        profiles.as_array_mut().expect("a list").push(added);
        settings::set(tx, Map::from_iter([("browserProfiles".to_string(), profiles)]))?;
        Ok(json!({ "id": id, "name": name, "created": true }))
    })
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
