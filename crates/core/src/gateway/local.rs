//! Douane on this machine, which the plugin of that name runs. Its address is not for a client to say, and its key is
//! one it makes for Boite.

use super::{KEY, Key, NO_KEY, changed, quotas, save};
use crate::{
    App,
    error::{Result, log},
    plugins,
    settings::settings,
    store::Tx,
    token, web,
};
use api::settings::{ProxyKind, ProxyMode, SubscriptionProxy};
use hyper::{Request, StatusCode, header::CONTENT_TYPE};
use serde_json::{Value, json};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(15);

/// The settings of a gateway that runs here, whatever a client says of its address.
pub fn here(enabled: bool, port: u16) -> Result<SubscriptionProxy> {
    let address = format!("http://127.0.0.1:{port}");
    Ok(serde_json::from_value(json!({
        "enabled": enabled, "kind": ProxyKind::Douane, "mode": ProxyMode::Local, "baseUrl": format!("{address}/v1"),
        "dashboardUrl": format!("{address}/admin/"),
    }))?)
}

pub fn is_here(proxy: &SubscriptionProxy) -> bool {
    proxy.mode == Some(ProxyMode::Local)
}

/// The one of the settings, if it is one that runs here.
fn chosen(tx: &Tx) -> Result<Option<SubscriptionProxy>> {
    Ok(settings(tx)?.subscription_proxy.filter(|proxy| proxy.mode == Some(ProxyMode::Local)))
}

/// It listens on this port now.
pub fn follow(tx: &mut Tx, port: u16) -> Result<()> {
    let Some(proxy) = chosen(tx)? else { return Ok(()) };
    let next = here(proxy.enabled, port)?;
    if next != proxy {
        save(tx, &next)?;
    }
    Ok(())
}

/// It is up: Boite gets its key, and asks again what it can do.
pub async fn ready(app: &'static App) {
    make_key(app).await;
    let done = app.write(|tx| {
        let Some(proxy) = chosen(tx)?.filter(|proxy| proxy.enabled) else { return Ok(()) };
        changed(tx, None, Some(&proxy))?;
        quotas::forget(tx)
    });
    if let Err(error) = done {
        log!("the gateway of this machine: {error:?}");
    }
}

/// The settings changed: a gateway that already runs may have no key for Boite yet.
pub fn prepare(tx: &mut Tx) {
    tx.then(|app| {
        if plugins::has_douane(app) {
            tokio::spawn(make_key(app));
        }
    });
}

/// Has it make a key for Boite, unless one is known. Without it the owner can still give one.
async fn make_key(app: &'static App) {
    // One at a time, or each would leave a client behind in Douane.
    let _alone = app.repositories.lock(app.dir.join("douane")).await;
    let wanted = app.write(|tx| {
        let has_key = tx.document::<Key>(KEY)?.text.is_some_and(|key| key != NO_KEY);
        Ok(chosen(tx)?.filter(|proxy| proxy.enabled && !has_key))
    });
    let Ok(Some(proxy)) = wanted else { return };
    match new_client(&proxy).await {
        Ok(None) => {}
        Ok(Some(key)) => {
            let kept = app.write(|tx| {
                // What the owner did meanwhile stays.
                let is_same = chosen(tx)?.as_ref() == Some(&proxy);
                if !is_same || tx.document::<Key>(KEY)?.text.is_some_and(|key| key != NO_KEY) {
                    return Ok(());
                }
                tx.put_document(KEY, &Key { text: Some(key), revision: token::new() })?;
                changed(tx, None, Some(&proxy))
            });
            if kept.is_err() {
                log!("the key of the local Douane could not be saved");
            }
        }
        // Nothing of what it answered goes in the log: it can hold the key.
        Err(()) => log!(
            "Could not create the local Douane client key; set a client API key in the subscription proxy settings."
        ),
    }
}

/// None from an older Douane, which asks nobody for a key.
async fn new_client(proxy: &SubscriptionProxy) -> Result<Option<String>, ()> {
    let address = proxy.base_url.0.trim_end_matches("/v1");
    let asked = json!({ "name": "Boite", "access": { "all": true } }).to_string().into_bytes();
    let request = Request::post(format!("{address}/admin/api/clients")).header(CONTENT_TYPE, "application/json");
    let answer = web::member(request.body(asked).map_err(drop)?, LIMIT, 1 << 20).await.map_err(drop)?;
    if answer.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let said: Value = serde_json::from_slice(answer.body()).map_err(drop)?;
    let key = said["key"].as_str().filter(|key| answer.status().is_success() && super::is_key(key));
    key.map(|key| Some(key.into())).ok_or(())
}
