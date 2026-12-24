//! What a key of the owner's Tailscale does for contacts: it shares this machine with whoever is invited, accepts the
//! share of another one, and reads what [somebody it is shared with reaches](rules). The rules are never written.
//!
//! The key is in a file of its own that only this user can read. It goes to Tailscale and nowhere else: no answer, no
//! line of the log and no error holds it.

use super::{changed, check, own, port, rules, state::NAMED};
use crate::{
    App, disk,
    error::{Error, Result, log},
    router::Ctx,
    web,
};
use api::contacts::{KeyParams, Reachable, Share, Tailscale};
use hyper::{
    Method, Request,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    fs, io,
    net::Ipv4Addr,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};
use tokio::time::Instant;

const API: &str = "https://api.tailscale.com/api/v2";
pub const KEY: &str = "contacts-tailscale-key";
/// Where the page is that shares a machine with somebody, whoever makes it.
const PAGES: &str = "https://login.tailscale.com/";

#[derive(Default)]
pub struct Live {
    /// Grows each time the key changes: what the one before was told is worth nothing.
    change: AtomicU64,
    device: Mutex<Option<(Instant, Ipv4Addr, Device)>>,
    state: tokio::sync::Mutex<Option<Read>>,
}

/// What was read last, when, with which key and of which address.
type Read = (Instant, u64, Option<Ipv4Addr>, Tailscale);

/// This machine as Tailscale has it.
#[derive(Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub addresses: Vec<String>,
    pub tags: Vec<String>,
}

/// Why Tailscale did not do it, with the status it gave.
struct Failed(String, Option<u16>);

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self(why, None)
    }
}

/// Keeps another key, or forgets the one there is.
pub async fn set(Ctx { app, .. }: Ctx, KeyParams { key }: KeyParams) -> Result<Tailscale> {
    let path = app.dir.join(KEY);
    if let Some(key) = key {
        app.read(|view| check(view))?;
        let key = key.trim();
        let is_one = key.strip_prefix("tskey-").is_some_and(|rest| (10..=200).contains(&rest.len()) && is_plain(rest));
        if !is_one {
            let why = "expected a Tailscale API key starting with tskey-, or null to clear it";
            return Err(Error::Invalid(format!("key: {why}")));
        }
        disk::write_private(&path, key.as_bytes())?;
    } else if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error.into());
    }
    app.contacts.shares.change.fetch_add(1, Relaxed);
    *app.contacts.shares.device.lock() = None;
    app.write(|tx| {
        changed(tx);
        Ok(())
    })?;
    Ok(state(app).await)
}

fn is_plain(text: &str) -> bool {
    text.bytes().all(|letter| letter.is_ascii_alphanumeric() || b"_-".contains(&letter))
}

fn key(app: &App) -> Option<String> {
    fs::read_to_string(app.dir.join(KEY)).ok().map(|key| key.trim().to_owned()).filter(|key| !key.is_empty())
}

pub fn has_key(app: &App) -> bool {
    app.dir.join(KEY).exists()
}

/// This machine in Tailscale, and who reaches it there. Read again after a minute at the soonest.
pub async fn state(app: &'static App) -> Tailscale {
    let own = own(app).await;
    let mut known = app.contacts.shares.state.lock().await;
    let change = app.contacts.shares.change.load(Relaxed);
    if let Some((at, with, address, state)) = &*known
        && (at.elapsed() < NAMED, with, address) == (true, &change, &own.address)
    {
        return Tailscale { fqdn: own.name.or(state.fqdn.clone()), ..state.clone() };
    }
    let api_key = has_key(app);
    let mut state = Tailscale { fqdn: None, api_key, policy: Reachable::Unknown, policy_fix: None };
    if let Some(address) = own.address.filter(|_| api_key) {
        match tokio::join!(device(app, address), call(app, Method::GET, "/tailnet/-/acl", None)) {
            (Ok(device), said) => {
                match said {
                    Ok(said) => (state.policy, state.policy_fix) = rules::judge(&said, &device, port(app)),
                    Err(error) => log!("contacts: the Tailscale API could not be read: {}", error.0),
                }
                state.fqdn = Some(device.name);
            }
            (Err(error), _) => log!("contacts: the Tailscale API could not be read: {}", error.0),
        }
    }
    *known = Some((Instant::now(), change, own.address, state.clone()));
    Tailscale { fqdn: own.name.or(state.fqdn.clone()), ..state }
}

/// Shares this machine with one person. The owner does it when that fails, and reads why.
pub async fn share(app: &App, address: Option<Ipv4Addr>) -> Share {
    let by_hand = |reason: String| Share::Manual { reason };
    if !has_key(app) {
        let how = "share this machine with the invitee from the Tailscale admin console";
        return by_hand(format!("No Tailscale API key is stored: {how}."));
    }
    let Some(address) = address else { return by_hand("This machine is not on a tailnet.".into()) };
    match create(app, address).await {
        Ok(url) => Share::Created { url },
        Err(Failed(why, _)) => by_hand(format!(
            "The share could not be created ({why}): share this machine from the Tailscale admin console."
        )),
    }
}

async fn create(app: &App, address: Ipv4Addr) -> Result<String, Failed> {
    let known = app.contacts.shares.device.lock().clone();
    let known = known.filter(|(at, of, _)| at.elapsed() < NAMED && *of == address).map(|(.., device)| device.id);
    let missing = match &known {
        Some(id) => match invite(app, id).await {
            Err(error @ Failed(_, Some(404))) => Some(error),
            done => return done,
        },
        None => None,
    };
    // It may be there under another name since: one that signs in again is a new machine.
    let device = device(app, address).await?;
    match missing {
        Some(error) if known.as_ref() == Some(&device.id) => Err(error),
        _ => invite(app, &device.id).await,
    }
}

async fn invite(app: &App, id: &str) -> Result<String, Failed> {
    let asked = json!([{ "multiUse": false, "allowExitNode": false }]);
    let said = call(app, Method::POST, &format!("/device/{id}/device-invites"), Some(asked)).await?;
    let url = said[0]["inviteUrl"].as_str().filter(|url| url.starts_with(PAGES));
    url.map(str::to_owned).ok_or_else(|| "Tailscale API gave no share link".to_owned().into())
}

/// Takes the share of a machine of another tailnet, which this one reaches from then on.
pub async fn accept(app: &App, share: &str) -> Result<(), String> {
    let asked = json!([{ "invite": share }]);
    call(app, Method::POST, "/device-invites/-/accept", Some(asked)).await.map(drop).map_err(|Failed(why, _)| why)
}

/// This machine, found by its address.
async fn device(app: &App, address: Ipv4Addr) -> Result<Device, Failed> {
    let said = call(app, Method::GET, "/tailnet/-/devices", None).await?;
    let all = |list: &Value| -> Vec<String> {
        list.as_array().into_iter().flatten().filter_map(|one| one.as_str().map(str::to_owned)).collect()
    };
    let is_own = |device: &&Value| all(&device["addresses"]).contains(&address.to_string());
    let found = said["devices"].as_array().into_iter().flatten().find(is_own).and_then(|device| {
        let id = device["nodeId"].as_str().or(device["id"].as_str());
        Some(Device {
            id: id.filter(|id| (1..=100).contains(&id.len()) && is_plain(id))?.into(),
            name: device["name"].as_str()?.trim_end_matches('.').to_lowercase(),
            addresses: all(&device["addresses"]),
            tags: all(&device["tags"]),
        })
    });
    let device = found.ok_or_else(|| format!("this machine ({address}) is not among the tailnet's devices"))?;
    *app.contacts.shares.device.lock() = Some((Instant::now(), address, device.clone()));
    Ok(device)
}

/// Asks Tailscale. A failure names what was asked, and the status.
async fn call(app: &App, method: Method, path: &str, body: Option<Value>) -> Result<Value, Failed> {
    let change = app.contacts.shares.change.load(Relaxed);
    let Some(key) = key(app) else { return Err("no Tailscale API key stored".to_owned().into()) };
    let what = format!("Tailscale API {method} {path}");
    let mut request = Request::builder()
        .method(method)
        .uri(format!("{API}{path}"))
        .header(AUTHORIZATION, format!("Bearer {key}"))
        .header(ACCEPT, "application/json");
    if body.is_some() {
        request = request.header(CONTENT_TYPE, "application/json");
    }
    let request = request.body(body.map(|body| body.to_string().into_bytes()).unwrap_or_default());
    let answer = match request {
        Ok(request) => web::send(request).await.ok(),
        Err(_) => None,
    };
    let answer = answer.ok_or_else(|| format!("{what} did not answer"))?;
    if app.contacts.shares.change.load(Relaxed) != change {
        return Err("Tailscale API key changed during the request".to_owned().into());
    }
    let status = answer.status();
    if !status.is_success() {
        return Err(Failed(format!("{what} answered {}", status.as_u16()), Some(status.as_u16())));
    }
    match answer.body() {
        body if body.is_empty() => Ok(Value::Null),
        body => serde_json::from_slice(body).map_err(|_| format!("{what} answered something other than JSON").into()),
    }
}
