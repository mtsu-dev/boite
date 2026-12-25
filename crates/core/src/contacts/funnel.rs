//! The way in for contacts of another network: three routes of this core on the internet, through Tailscale Funnel.
//!
//! What is said on them is signed and sealed already. Funnel opens a whole port, so they take one that serves nothing
//! else, and never 443, where the phone comes in. An invitation for another network is the owner's consent, and they are
//! closed once no contact and no invitation needs them. What Tailscale prints stays here.

use super::{JOIN, LINK, invite, moved, public};
use crate::{
    App,
    devices::tailscale::{self, CHANGE, Daemon, LOOK, Said, page, program, run},
    error::{Error, Result, log},
    group, policy,
};
use api::{
    Time,
    contacts::{Funnel, FunnelStatus as Status, Updated},
    policy::Rule,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, slice, time::Duration};
use tokio::{
    sync::MutexGuard,
    task::AbortHandle,
    time::{Instant, sleep},
};

/// Where the routes may lead to while they are open: a core that comes back on another port knows them by it.
pub const DOCUMENT: &str = "contacts:funnel";
const ROUTES: [&str; 3] = [JOIN, LINK, group::ASK];
/// The ports that Funnel offers besides 443.
const PORTS: [u16; 2] = [8443, 10_000];
/// How soon the way in is tried again from outside: twice as long each time, then this often for as long as the owner
/// waits to send the link, and then this often.
const FIRST: Duration = Duration::from_millis(50);
const SOON: Duration = Duration::from_secs(5);
const SOON_FOR: Duration = Duration::from_secs(5 * 60);
const LATER: Duration = Duration::from_secs(30);
/// Tailscale may forget to publish the name: turning Funnel off and on again helps.
const REPAIR: Duration = Duration::from_secs(10 * 60);
const GIVE_UP: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Opened {
    targets: Vec<String>,
}

#[derive(Default)]
pub struct Live {
    /// Whoever changes what Tailscale serves has it, until it is written down who needs that.
    turn: tokio::sync::Mutex<()>,
    shown: Mutex<Option<Funnel>>,
    watching: Mutex<Option<AbortHandle>>,
}

/// What `tailscale serve status --json` says.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Served {
    #[serde(rename = "TCP")]
    tcp: BTreeMap<String, Value>,
    web: BTreeMap<String, Site>,
    allow_funnel: BTreeMap<String, bool>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Site {
    handlers: BTreeMap<String, Leads>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Leads {
    proxy: String,
}

fn refused(why: &str) -> Error {
    Error::Unavailable(format!("contacts.invite: {why}"))
}

/// The same with the page where the owner puts it right.
fn sent_to(page: &str, why: &str) -> Error {
    Error::Away(format!("contacts.invite: {why}"), json!({ "actionUrl": page }))
}

/// What the owner sees of the way in, if there is one.
pub fn shown(app: &App) -> Option<Funnel> {
    app.contacts.funnel.shown.lock().clone()
}

/// Whoever has it opens the way in, and keeps it until the invitation that needs it is written down.
pub async fn turn(app: &'static App) -> MutexGuard<'static, ()> {
    app.contacts.funnel.turn.lock().await
}

/// Opens the way in and gives its address. Asks for the [turn].
pub async fn open(app: &'static App) -> Result<String> {
    let before = opened(app)?.unwrap_or_default().targets;
    let older: Vec<String> = before.into_iter().filter(|target| *target != app.url).collect();
    let all = [slice::from_ref(&app.url), &older[..]].concat();
    // Before anything is open: this core may be stopped at any moment, and the next one closes it then.
    write(app, Some(all.clone()))?;
    let url = mount(app, &all).await?;
    match unmount(app, &older).await {
        Ok(()) => write(app, Some(vec![app.url.clone()]))?,
        Err(error) => log!("contacts: the Tailscale Funnel mounts of an older port could not be removed: {error:#}"),
    }
    Ok(url)
}

fn opened(app: &'static App) -> Result<Option<Opened>> {
    app.read(|view| view.document(DOCUMENT))
}

fn write(app: &'static App, targets: Option<Vec<String>>) -> Result<()> {
    app.write(|tx| tx.put_document(DOCUMENT, &targets.map(|targets| Opened { targets })))
}

/// Makes the way in be as the contacts need it: closed when none does, and where this core is now.
pub fn settle(app: &'static App) {
    host::task::spawn(async move {
        let _turn = turn(app).await;
        if let Err(error) = follow(app).await {
            log!("contacts: what Tailscale serves could not be changed: {:#}", error.into_anyhow());
        }
    });
}

async fn follow(app: &'static App) -> Result<()> {
    let Some(before) = opened(app)? else { return Ok(()) };
    // The owner may turn contacts on again: those who come this way find it then. The administrator closes it.
    let is_needed = app.read(|view| invite::is_needed(view, Time::now()))? && !policy::forbids(Rule::NetworkContacts);
    if !is_needed {
        if let Some(watching) = app.contacts.funnel.watching.lock().take() {
            watching.abort();
        }
        show(app, None);
        unmount(app, &[slice::from_ref(&app.url), &before.targets[..]].concat()).await?;
        return write(app, None);
    }
    if shown(app).is_some() {
        return Ok(());
    }
    let url = if before.targets == [app.url.clone()] { address(app).await? } else { Some(open(app).await?) };
    if let Some(url) = url {
        watch(app, url);
    }
    Ok(())
}

/// Tries the way in from outside until somebody would come through. The owner sees that before the link is sent.
pub fn watch(app: &'static App, url: String) {
    let is_watched = |watching: &AbortHandle| !watching.is_finished();
    let mut watching = app.contacts.funnel.watching.lock();
    if watching.as_ref().is_some_and(is_watched) && shown(app).is_some_and(|shown| shown.url == url) {
        return;
    }
    if let Some(before) = watching.take() {
        before.abort();
    }
    show(app, Some(Funnel { url: url.clone(), status: Status::Checking, checked_at: None, repaired: false }));
    *watching = Some(host::task::spawn(keep_looking(app, url)).abort_handle());
}

async fn keep_looking(app: &'static App, mut url: String) {
    let (start, mut since, mut is_broken, mut is_repaired) = (Instant::now(), Instant::now(), false, false);
    let mut wait = FIRST;
    loop {
        let status = public::look(app, &url).await;
        let is_lost = status == Status::Unpublished || is_broken && status != Status::Ready;
        if is_lost && !is_repaired && since.elapsed() >= REPAIR {
            let _turn = turn(app).await;
            match again(app).await {
                Ok(now) => {
                    log!(Info, "contacts: {now} was not published: Tailscale Funnel was turned off and on again");
                    (url, is_repaired, is_broken, wait) = (now, true, false, FIRST);
                }
                Err(error) => {
                    log!("contacts: Tailscale Funnel could not be turned off and on again: {error:#}");
                    is_broken = true;
                }
            }
            since = Instant::now();
        }
        let status = if is_repaired && wait == FIRST { Status::Checking } else { status };
        show(app, Some(Funnel { url: url.clone(), status, checked_at: Some(Time::now()), repaired: is_repaired }));
        if status == Status::Ready || start.elapsed() >= GIVE_UP {
            return;
        }
        sleep(wait).await;
        wait = if since.elapsed() < SOON_FOR { (wait * 2).min(SOON) } else { LATER };
    }
}

async fn again(app: &'static App) -> anyhow::Result<String> {
    unmount(app, slice::from_ref(&app.url)).await?;
    open(app).await.map_err(Error::into_anyhow)
}

fn show(app: &'static App, now: Option<Funnel>) {
    let before = std::mem::replace(&mut *app.contacts.funnel.shown.lock(), now.clone());
    let url = |funnel: &Option<Funnel>| funnel.as_ref().map(|it| it.url.clone());
    if now.is_some() && url(&before) != url(&now) {
        moved(app);
    }
    let seen = |funnel: Option<Funnel>| funnel.map(|it| (it.url, it.status, it.repaired));
    if seen(before) != seen(now) {
        app.hub.lock().emit(&Updated {});
    }
}

/// The address of the way in, if it is open already.
async fn address(app: &'static App) -> Result<Option<String>> {
    let (name, served) = look(app).await?;
    let place = place(&served, &name, slice::from_ref(&app.url));
    Ok(place.filter(|(_, missing)| missing.len() < ROUTES.len()).map(|(port, _)| format!("https://{name}:{port}")))
}

/// The name of this machine and what Tailscale serves on it, or what its owner has to do first.
async fn look(app: &App) -> Result<(String, Served)> {
    let (status, served) =
        tokio::join!(run(app, &["status", "--json"], LOOK), run(app, &["serve", "status", "--json"], LOOK));
    let Ok(daemon) = serde_json::from_str::<Daemon>(&status.stdout) else {
        return Err(refused("Tailscale is not running on this machine; start it, then invite again"));
    };
    if daemon.backend_state != "Running" {
        return Err(refused("Tailscale is not connected on this machine; sign in, then invite again"));
    }
    let Some(name) = daemon.name() else { return Err(refused(tailscale::NAMELESS)) };
    if !name.ends_with(".ts.net") {
        return Err(refused(
            "Tailscale Funnel needs a tailscale.com tailnet, and this machine is on another one (Headscale has no \
             Funnel); ask the other owner to invite you, or invite them onto your tailnet",
        ));
    }
    if !daemon.is_certified(&name) {
        let page = tailscale::names();
        let why = "Tailscale Funnel needs HTTPS certificates; turn on MagicDNS and HTTPS at";
        return Err(sent_to(&page, &format!("{why} {page}, then invite again")));
    }
    let said = served.stdout.trim();
    let served = if said.is_empty() && served.ok { Ok(Served::default()) } else { serde_json::from_str(said) }
        .map_err(|_| failed(&served))?;
    Ok((name, served))
}

/// The first port that carries these routes and nothing else, or nothing at all, and the routes that are missing there.
fn place(served: &Served, name: &str, targets: &[String]) -> Option<(u16, Vec<&'static str>)> {
    let mut free = None;
    for port in PORTS {
        let site = format!("{name}:{port}");
        let Some(handlers) = served.web.get(&site).map(|site| &site.handlers).filter(|all| !all.is_empty()) else {
            // One that is passed on whole belongs to somebody else.
            if !served.tcp.contains_key(&port.to_string()) {
                free = free.or(Some(port));
            }
            continue;
        };
        let leads = |path: &str, target: &String| {
            handlers.get(path).is_some_and(|leads| leads.proxy.strip_suffix(path) == Some(target))
        };
        let is_ours =
            |path: &String| ROUTES.contains(&path.as_str()) && targets.iter().any(|target| leads(path, target));
        if handlers.keys().all(is_ours) {
            let is_public = served.allow_funnel.get(&site) == Some(&true);
            let is_there = |path: &&str| is_public && targets.first().is_some_and(|target| leads(path, target));
            return Some((port, ROUTES.into_iter().filter(|path| !is_there(path)).collect()));
        }
    }
    free.map(|port| (port, ROUTES.to_vec()))
}

/// Puts the routes there that are missing. They lead to the first of `targets`.
async fn mount(app: &App, targets: &[String]) -> Result<String> {
    if program().is_none() {
        return Err(refused(
            "the tailscale command was not found on this machine; install Tailscale to invite someone from another \
             network",
        ));
    }
    let (name, served) = look(app).await?;
    let Some((port, missing)) = place(&served, &name, targets) else {
        return Err(refused(
            "Tailscale already serves something else on ports 8443 and 10000 of this machine, the ones Funnel offers \
             besides 443",
        ));
    };
    for path in missing {
        let (at, on) = (format!("--https={port}"), format!("--set-path={path}"));
        let said = run(app, &["funnel", "--bg", &at, &on, &format!("{}{path}", app.url)], CHANGE).await;
        if !said.ok {
            return Err(failed(&said));
        }
    }
    Ok(format!("https://{name}:{port}"))
}

/// Takes the routes away that lead to one of `targets`, and nothing else that Tailscale serves.
async fn unmount(app: &App, targets: &[String]) -> anyhow::Result<()> {
    if targets.is_empty() {
        return Ok(());
    }
    anyhow::ensure!(program().is_some(), "the tailscale command was not found");
    let said = run(app, &["serve", "status", "--json"], LOOK).await;
    anyhow::ensure!(said.ok, "tailscale serve status failed");
    let served = match said.stdout.trim() {
        "" => Served::default(),
        said => serde_json::from_str(said).map_err(|_| anyhow::anyhow!("tailscale serve status is no JSON"))?,
    };
    for (site, Site { handlers }) in served.web {
        let port = site.rsplit(':').next().and_then(|port| port.parse().ok()).filter(|port| PORTS.contains(port));
        let Some(port) = port else { continue };
        for (path, Leads { proxy }) in handlers {
            let is_ours = |target: &String| proxy.strip_suffix(path.as_str()) == Some(target);
            if ROUTES.contains(&path.as_str()) && targets.iter().any(is_ours) {
                let (at, on) = (format!("--https={port}"), format!("--set-path={path}"));
                let off = run(app, &["serve", &at, &on, "off"], LOOK).await;
                anyhow::ensure!(off.ok, "tailscale serve could not remove {path} on {port}");
            }
        }
    }
    Ok(())
}

/// What the owner has to do after a command that was refused.
fn failed(said: &Said) -> Error {
    let words = format!("{}\n{}", said.stdout, said.stderr);
    if let Some(page) = page(&words) {
        let why =
            format!("Tailscale Funnel is not allowed for this machine yet; allow it at {page}, then invite again");
        return sent_to(&page, &why);
    }
    let words = words.to_lowercase();
    let says = |all: &[&str]| all.iter().any(|one| words.contains(one));
    if says(&["https must be enabled", "https is not enabled"]) {
        let page = tailscale::names();
        let why = format!("Tailscale Funnel needs HTTPS certificates; turn them on at {page}, then invite again");
        return sent_to(&page, &why);
    }
    if says(&["no-funnel"]) || words.lines().any(|line| line.contains("funnel") && line.contains("node attribute")) {
        return refused(
            "the tailnet policy does not give this machine the \"funnel\" node attribute; add it in the Tailscale \
             admin console, then invite again",
        );
    }
    if says(&["access denied", "permission denied", "operator", "sudo", "requires root", "not allowed"]) {
        return refused(
            "Tailscale refused to change what this machine serves; run \"tailscale set --operator=$USER\" as an \
             administrator, then invite again",
        );
    }
    refused(&format!("Tailscale Funnel could not be turned on{}", if said.late { " (no answer)" } else { "" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_routes_take_a_port_that_nobody_else_has() {
        let own = ["http://127.0.0.1:7337".to_string(), "http://127.0.0.1:7000".to_string()];
        let found = |served: Value| {
            let served: Served = serde_json::from_value(served).unwrap();
            place(&served, "desk.a.ts.net", &own).map(|(port, missing)| (port, missing.len()))
        };
        let web = |port: u16, to: &str, paths: &[&str]| {
            let handlers: serde_json::Map<_, _> =
                paths.iter().map(|path| (path.to_string(), json!({ "Proxy": format!("{to}{path}") }))).collect();
            json!({ format!("desk.a.ts.net:{port}"): { "Handlers": handlers } })
        };
        assert_eq!(found(json!({})), Some((8443, 3)));
        assert_eq!(found(json!({ "TCP": { "8443": { "TCPForward": "127.0.0.1:22" } } })), Some((10_000, 3)));
        assert_eq!(found(json!({ "TCP": { "8443": {}, "10000": {} } })), None);
        let public = json!({ "desk.a.ts.net:8443": true });
        let ours = web(8443, &own[0], &ROUTES);
        assert_eq!(found(json!({ "Web": ours, "AllowFunnel": public })), Some((8443, 0)));
        assert_eq!(found(json!({ "Web": ours })), Some((8443, 3)), "they were not on the internet");
        assert_eq!(found(json!({ "Web": web(8443, &own[1], &ROUTES), "AllowFunnel": public })), Some((8443, 3)));
        assert_eq!(found(json!({ "Web": web(8443, &own[0], &["/", JOIN]) })), Some((10_000, 3)));
        assert_eq!(found(json!({ "Web": web(8443, "http://127.0.0.1:9", &ROUTES) })), Some((10_000, 3)));
    }

    #[test]
    fn a_refusal_says_what_to_do_and_nothing_that_tailscale_printed() {
        let said = |stderr: &str| {
            failed(&Said { ok: false, late: false, stdout: "tskey-auth-secret".into(), stderr: stderr.into() })
                .problem()
        };
        let page = "https://login.tailscale.com/f/funnel?node=n1";
        assert_eq!(said(&format!("Visit {page} first")).data.unwrap()["actionUrl"], page);
        for (printed, words) in [
            ("https must be enabled in the admin panel", "turn them on at"),
            ("Funnel not available; \"funnel\" node attribute not set", "\"funnel\" node attribute"),
            ("access denied: serve config denied", "tailscale set --operator=$USER"),
            ("something else", "could not be turned on"),
        ] {
            let problem = said(printed);
            assert!(problem.message.contains(words) && !problem.message.contains("tskey"), "{}", problem.message);
            assert_eq!(problem.code, api::code::UNAVAILABLE);
        }
    }
}
