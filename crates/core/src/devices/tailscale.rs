//! HTTPS for a phone through `tailscale serve`, on the name this machine has in its tailnet.
//!
//! Port 443 belongs to the machine: what it already leads to stays, unless the owner says to replace it. What the
//! program prints can hold a key, so whoever runs it passes on a word that says what went wrong, and nothing of it.

use crate::{
    App,
    error::Result,
    router::Routes,
    settings::{self, settings},
};
use api::devices::{
    EnableParams, Tailnet, TailnetDisable, TailnetEnable, TailnetProblem as Problem, TailnetState as State,
    TailnetStatus,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{env, io, net::IpAddr, net::Ipv4Addr, path::PathBuf, time::Duration};

pub const LOOK: Duration = Duration::from_secs(5);
pub const CHANGE: Duration = Duration::from_secs(15);
/// Where it is when `PATH` does not say.
const PLACES: [&str; 4] = [
    r"C:\Program Files\Tailscale\tailscale.exe",
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
    "/usr/local/bin/tailscale",
    "/opt/homebrew/bin/tailscale",
];
/// What an owner reads whose machine has an address in the tailnet and no name.
pub const NAMELESS: &str = "Tailscale gave this machine no name; turn MagicDNS on for the tailnet, then invite again";
const PAGES: &str = "https://login.tailscale.com/";
const OFF: &[&str] = &["serve", "--https=443", "off"];

pub fn routes(routes: &mut Routes) {
    routes.call::<TailnetStatus, _>(|ctx, _| status(ctx.app));
    routes.call::<TailnetEnable, _>(|ctx, EnableParams { replace }| enable(ctx.app, replace));
    routes.call::<TailnetDisable, _>(|ctx, _| disable(ctx.app));
}

/// What `tailscale status --json` says, as far as it matters here.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Daemon {
    pub backend_state: String,
    #[serde(rename = "AuthURL")]
    auth_url: String,
    #[serde(rename = "Self")]
    own: Machine,
    cert_domains: Option<Vec<String>>,
    current_tailnet: Option<Map<String, Value>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Machine {
    #[serde(rename = "DNSName")]
    name: String,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<IpAddr>>,
}

impl Daemon {
    /// The name of this machine in its tailnet.
    pub fn name(&self) -> Option<String> {
        let name = self.own.name.trim_end_matches('.').to_lowercase();
        Some(name).filter(|name| !name.is_empty())
    }

    /// Whether it can show that a name is its own, as a browser asks.
    pub fn is_certified(&self, name: &str) -> bool {
        let is_it = |domain: &String| domain.trim_end_matches('.').eq_ignore_ascii_case(name);
        !name.is_empty() && self.cert_domains.iter().flatten().any(is_it)
    }
}

async fn status(app: &'static App) -> Result<Tailnet> {
    let nothing = Tailnet {
        state: State::Missing,
        dns_name: None,
        url: None,
        served_target: None,
        target: app.url.clone(),
        public_url_matches: false,
        detail: None,
        action_url: None,
    };
    if program().is_none() {
        return Ok(nothing);
    }
    let said = run(app, &["status", "--json"], LOOK).await;
    let Ok(daemon) = serde_json::from_str::<Daemon>(&said.stdout) else {
        // Nothing answers it: it is not running, or this user may not ask.
        return Ok(match said.problem() {
            detail @ (Problem::Timeout | Problem::PermissionDenied) => {
                Tailnet { state: State::Error, detail: Some(detail), ..nothing }
            }
            _ => Tailnet { state: State::Stopped, ..nothing },
        });
    };
    match &*daemon.backend_state {
        "Running" => {}
        "NeedsLogin" | "NeedsMachineAuth" => {
            return Ok(Tailnet { state: State::NeedsLogin, action_url: page(&daemon.auth_url), ..nothing });
        }
        _ => return Ok(Tailnet { state: State::Stopped, ..nothing }),
    }
    let name = daemon.name().unwrap_or_default();
    let named =
        daemon.current_tailnet.as_ref().is_none_or(|tailnet| tailnet.get("MagicDNSEnabled") != Some(&false.into()));
    if !named || !daemon.is_certified(&name) {
        let dns_name = Some(name).filter(|name| !name.is_empty());
        let action_url = Some(names());
        return Ok(Tailnet { state: State::HttpsDisabled, dns_name, action_url, ..nothing });
    }
    let url = format!("https://{name}");
    let public_url_matches = app.read(|view| settings(view))?.public_url.is_some_and(|own| own.0 == url);
    let ready = Tailnet { url: Some(url), dns_name: Some(name.clone()), public_url_matches, ..nothing };
    let said = run(app, &["serve", "status", "--json"], LOOK).await;
    let Ok(config) = serde_json::from_str(if said.ok && said.stdout.trim().is_empty() { "{}" } else { &said.stdout })
    else {
        return Ok(Tailnet { state: State::Error, detail: Some(said.problem()), ..ready });
    };
    let served_target = served(&config, &name);
    let state = match &served_target {
        None => State::Off,
        Some(target) if is_same(target, &ready.target) => State::On,
        Some(_) => State::Conflict,
    };
    Ok(Tailnet { state, served_target, ..ready })
}

/// A machine that is not ready answers with what it lacks.
async fn enable(app: &'static App, replace: bool) -> Result<Tailnet> {
    let before = status(app).await?;
    match before.state {
        State::On => return adopt(app, before),
        State::Off => {}
        State::Conflict if replace => {
            let off = run(app, OFF, CHANGE).await;
            if !off.ok {
                return Ok(failed(before, &off));
            }
        }
        _ => return Ok(before),
    }
    let on = run(app, &["serve", "--bg", "--https=443", &before.target], CHANGE).await;
    let after = status(app).await?;
    if after.state == State::On { adopt(app, after) } else { Ok(failed(after, &on)) }
}

async fn disable(app: &'static App) -> Result<Tailnet> {
    let mut now = status(app).await?;
    if now.state == State::On {
        let off = run(app, OFF, CHANGE).await;
        if !off.ok {
            return Ok(failed(now, &off));
        }
        now = status(app).await?;
    }
    if now.public_url_matches && now.state != State::On {
        publish(app, Value::Null)?;
        now.public_url_matches = false;
    }
    Ok(now)
}

fn adopt(app: &'static App, now: Tailnet) -> Result<Tailnet> {
    if !now.public_url_matches {
        publish(app, now.url.clone().into())?;
    }
    Ok(Tailnet { public_url_matches: true, ..now })
}

fn publish(app: &'static App, url: Value) -> Result<()> {
    app.write(|tx| settings::set(tx, Map::from_iter([("publicUrl".into(), url)]))).map(drop)
}

fn failed(now: Tailnet, said: &Said) -> Tailnet {
    // A tailnet that never served anything prints a page where its owner allows it, and waits.
    match page(&said.stdout).or_else(|| page(&said.stderr)) {
        Some(page) => Tailnet { detail: Some(Problem::ServeConsent), action_url: Some(page), ..now },
        None => Tailnet { detail: Some(said.problem()), ..now },
    }
}

/// What it printed. Nobody reads it but whoever asked.
pub struct Said {
    pub ok: bool,
    pub late: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Said {
    fn problem(&self) -> Problem {
        let said = format!("{}\n{}", self.stdout, self.stderr).to_lowercase();
        let says = |words: &[&str]| words.iter().any(|word| said.contains(word));
        if says(&["login.tailscale.com/f/serve", "serve is not enabled", "https is not enabled", "enable https"]) {
            Problem::ServeConsent
        } else if says(&["not logged in", "needslogin", "logged out", "log in"]) {
            Problem::NotLoggedIn
        } else if says(&["access denied", "permission denied", "operator", "sudo", "requires root", "not allowed"]) {
            Problem::PermissionDenied
        } else if self.late {
            Problem::Timeout
        } else {
            Problem::Unknown
        }
    }
}

/// This machine in the tailnet that it is connected to, if it is.
#[derive(Clone, Default)]
pub struct Own {
    pub name: Option<String>,
    pub address: Option<Ipv4Addr>,
}

pub async fn own(app: &App) -> Own {
    // A test of the core is no machine of the tailnet it runs in.
    let is_out = env::var_os("BOITE_TAILNET").is_some_and(|open| open == "0");
    if is_out && env::var_os("BOITE_TAILSCALE_CLI").is_none() || program().is_none() {
        return Own::default();
    }
    let said = run(app, &["status", "--json"], LOOK).await;
    let daemon = serde_json::from_str::<Daemon>(&said.stdout).ok().filter(|it| it.backend_state == "Running");
    let Some(daemon) = daemon else { return Own::default() };
    let first = |addresses: &Vec<IpAddr>| {
        addresses.iter().find_map(|at| if let IpAddr::V4(at) = at { Some(*at) } else { None })
    };
    Own { name: daemon.name(), address: daemon.own.addresses.as_ref().and_then(first) }
}

/// The page where an owner turns on the names and the certificates of the tailnet.
pub fn names() -> String {
    format!("{PAGES}admin/dns")
}

/// `BOITE_TAILSCALE_CLI` names another one.
pub fn program() -> Option<PathBuf> {
    let given = env::var_os("BOITE_TAILSCALE_CLI").filter(|given| !given.is_empty()).map(PathBuf::from);
    given
        .or_else(|| host::locate("tailscale"))
        .or_else(|| PLACES.into_iter().map(PathBuf::from).find(|place| place.is_file()))
}

pub async fn run(app: &App, args: &[&str], limit: Duration) -> Said {
    let program = program().unwrap_or_default();
    match host::command(&app.dir, &program.to_string_lossy(), args, limit).await {
        Ok(host::Finished { ok, stdout, stderr }) => Said { ok, late: false, stdout, stderr },
        Err(error) => {
            let late = error.downcast_ref::<io::Error>().is_none();
            Said { ok: false, late, stdout: String::new(), stderr: error.to_string() }
        }
    }
}

/// A page of Tailscale in what it printed.
pub fn page(said: &str) -> Option<String> {
    let page = &said[said.find(PAGES)?..];
    let end = page.find(|c: char| !c.is_ascii_alphanumeric() && !"_./?=&%-:".contains(c));
    Some(page[..end.unwrap_or(page.len())].into())
}

/// What port 443 leads to under this name, from `tailscale serve status --json`.
fn served(config: &Value, name: &str) -> Option<String> {
    let handlers = config["Web"][format!("{name}:443")]["Handlers"].as_object();
    if let Some(handlers) = handlers.filter(|handlers| !handlers.is_empty()) {
        if let (1, Some(target)) = (handlers.len(), handlers.get("/").and_then(|root| root["Proxy"].as_str())) {
            return Some(target.into());
        }
        let leads = |(path, to): (&String, &Value)| {
            format!("{path} → {}", to["Proxy"].as_str().or(to["Path"].as_str()).unwrap_or("text"))
        };
        return Some(handlers.iter().map(leads).collect::<Vec<_>>().join(", "));
    }
    let tcp = &config["TCP"]["443"];
    let forward = tcp["TCPForward"].as_str().map(|to| format!("tcp://{to}"));
    forward.or_else(|| (!tcp.is_null()).then(|| "https".into()))
}

/// Whether an address leads to this core, whatever it calls this machine.
fn is_same(served: &str, target: &str) -> bool {
    let address = served.strip_prefix("http://").unwrap_or(served).trim_end_matches('/');
    let port = target.rsplit(':').next().unwrap_or_default();
    address.rsplit_once(':').is_some_and(|(host, to)| crate::server::LOOPBACK.contains(&host) && to == port)
}

#[cfg(test)]
mod tests {
    use super::{is_same, page, served};
    use serde_json::json;

    #[test]
    fn port_443_is_read_whatever_it_leads_to() {
        let web =
            |handlers| json!({ "TCP": { "443": { "HTTPS": true } }, "Web": { "a.b:443": { "Handlers": handlers } } });
        let cases = [
            (json!({}), None),
            (web(json!({ "/": { "Proxy": "http://127.0.0.1:7347" } })), Some("http://127.0.0.1:7347")),
            (web(json!({ "/": { "Text": "x" }, "/f": { "Path": "/srv" } })), Some("/ → text, /f → /srv")),
            (json!({ "TCP": { "443": { "TCPForward": "127.0.0.1:22" } } }), Some("tcp://127.0.0.1:22")),
            (json!({ "TCP": { "443": { "HTTPS": true } } }), Some("https")),
        ];
        for (config, leads) in cases {
            assert_eq!(served(&config, "a.b").as_deref(), leads, "{config}");
        }
        let here = |served| is_same(served, "http://127.0.0.1:7347");
        assert!(here("http://127.0.0.1:7347") && here("localhost:7347/"));
        assert!(!here("http://127.0.0.1:73470") && !here("http://10.0.0.1:7347") && !here("https://localhost:7347"));
        let said = "To enable, visit:\n\n\thttps://login.tailscale.com/f/serve?node=n1\n";
        assert_eq!(page(said).as_deref(), Some("https://login.tailscale.com/f/serve?node=n1"));
        assert_eq!(page("https://login.tailscale.com.evil/f"), None);
    }
}
