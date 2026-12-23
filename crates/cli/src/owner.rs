//! What the owner of a machine with no window types instead of its Settings: `boite-core pair`, `group` and `tailscale`,
//! on the core that runs there. What is printed is the answer alone, for a script to take.

use crate::{boite::word, core};
use anyhow::{Context, Result, anyhow, bail};
use api::{
    Empty,
    devices::{
        EnableParams, Pair, PairParams, Role, Tailnet, TailnetDisable, TailnetEnable, TailnetState, TailnetStatus,
    },
    group::{Create, Get, Group, Invite, Join, JoinParams, Leave, NameParams},
};
use client::Client;
use serde::Deserialize;
use std::{
    fs,
    io::{self, Read},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    process::ExitCode,
};
use tokio::runtime::Builder;

/// The options of a core that a value follows.
const VALUED: [&str; 5] = ["--public-url", "--port", "--host", "--data-dir", "--channel"];

pub fn run(command: &str, typed: &[&str]) -> ExitCode {
    let runtime = Builder::new_current_thread().enable_all().build();
    match runtime.map_err(Into::into).and_then(|runtime| runtime.block_on(answer(command, typed))) {
        Ok((said, code)) => {
            println!("{said}");
            ExitCode::from(code)
        }
        Err(error) => {
            eprintln!("boite-core {command}: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn answer(command: &str, typed: &[&str]) -> Result<(String, u8)> {
    let (mut words, mut options, mut switches) = (vec![], vec![], vec![]);
    let mut typed = typed.iter().copied();
    while let Some(one) = typed.next() {
        match one {
            one if VALUED.contains(&one) => options.extend([one].into_iter().chain(typed.next())),
            one if one.starts_with("--") => switches.push(one),
            one => words.push(one),
        }
    }
    if let ("group", ["join", _, ..]) = (command, &words[..]) {
        // Whoever lists the processes of this machine would read it, and could join first.
        bail!(
            "group join takes no argument: give the invitation on its standard input, so it stays out of the process \
             list"
        );
    }
    let core = client(&core::folder(&options)?).await?;
    match command {
        "pair" => pair(&core, switches.contains(&"--owner")).await.map(|url| (url, 0)),
        "group" => group(&core, &words).await.map(|said| (said, 0)),
        _ => {
            let now = tailscale(&core, &words, switches.contains(&"--replace")).await?;
            let is_ready = matches!(now.state, TailnetState::On | TailnetState::Off);
            Ok((told(&now), if is_ready { 0 } else { 2 }))
        }
    }
}

/// The core of a data folder, for the owner of that folder.
pub async fn client(folder: &Path) -> Result<Client> {
    #[derive(Deserialize)]
    struct Record {
        #[serde(default)]
        host: String,
        port: u16,
        token: String,
    }
    let file = folder.join("core.json");
    let record = fs::read(&file).with_context(|| format!("no core has run here: {} cannot be read", file.display()))?;
    let Record { host, port, token } =
        serde_json::from_slice(&record).with_context(|| format!("{} is damaged", file.display()))?;
    // One that listens on every address does so on this one.
    let host = host.parse::<IpAddr>().ok().filter(|host| !host.is_unspecified()).unwrap_or(Ipv4Addr::LOCALHOST.into());
    let (client, ..) = Client::connect(&format!("http://{}", SocketAddr::new(host, port)), &token, "cli").await?;
    Ok(client)
}

async fn call<M: api::Method>(core: &Client, params: M::Params) -> Result<M::Answer> {
    core.call::<M>(&params).await.map_err(|problem| anyhow!(problem.message))
}

async fn pair(core: &Client, is_owner: bool) -> Result<String> {
    let role = if is_owner { Role::Owner } else { Role::Device };
    let link = call::<Pair>(core, PairParams { role }).await?;
    let until = jiff::Timestamp::from_millisecond(link.expires_at.0)?;
    eprintln!("pairing link for the {} role, good for one use until {until}", word(&link.role));
    Ok(link.url)
}

async fn group(core: &Client, words: &[&str]) -> Result<String> {
    Ok(match words {
        [] | ["status", ..] => listed(call::<Get>(core, Empty {}).await?.as_ref()),
        ["create"] => bail!("group create expects a name"),
        ["create", name, ..] => listed(Some(&call::<Create>(core, NameParams { name: (*name).into() }).await?)),
        ["invite", ..] => call::<Invite>(core, Empty {}).await?.invite,
        ["join"] => {
            let mut invite = String::new();
            io::stdin().read_to_string(&mut invite)?;
            if invite.trim().is_empty() {
                bail!(
                    "group join reads the invitation \"group invite\" printed on a machine of the group from its \
                     standard input"
                );
            }
            listed(Some(&call::<Join>(core, JoinParams { invite: invite.trim().into() }).await?))
        }
        ["leave", ..] => {
            call::<Leave>(core, Empty {}).await?;
            listed(None)
        }
        [other, ..] => bail!("group expects status, create, invite, join or leave, got {other}"),
    })
}

fn listed(group: Option<&Group>) -> String {
    let Some(Group { name, own, cores, devices, .. }) = group else {
        return "this machine belongs to no group".into();
    };
    let many = |count: usize, what: &str| format!("{count} {what}{}", if count == 1 { "" } else { "s" });
    let mut lines = vec![format!("group {name}, {}, {}", many(cores.len(), "machine"), many(devices.len(), "device"))];
    lines.extend(cores.iter().map(|core| {
        let mark = if core.core_id == *own { '*' } else { ' ' };
        format!("  {mark} {}  {}", core.name, core.addresses.join(" "))
    }));
    lines.join("\n")
}

async fn tailscale(core: &Client, words: &[&str], replace: bool) -> Result<Tailnet> {
    match words.first().copied().unwrap_or("status") {
        "status" => call::<TailnetStatus>(core, Empty {}).await,
        "on" => call::<TailnetEnable>(core, EnableParams { replace }).await,
        "off" => call::<TailnetDisable>(core, Empty {}).await,
        other => bail!("tailscale takes status, on or off, got {other}"),
    }
}

fn told(now: &Tailnet) -> String {
    let url = now.url.as_deref().unwrap_or_default();
    let said = match now.state {
        TailnetState::Missing => "Tailscale is not installed on this machine.".into(),
        TailnetState::Stopped => "Tailscale is installed but not connected. Connect it, then try again.".into(),
        TailnetState::NeedsLogin => "Tailscale is signed out. Sign in, then try again.".into(),
        TailnetState::HttpsDisabled => "HTTPS certificates are off for this tailnet. Turn on MagicDNS and HTTPS in \
                                        the admin console (DNS page)."
            .into(),
        TailnetState::Off => format!("Ready: {url} is not served. Run \"boite-core tailscale on\"."),
        TailnetState::On => {
            let links = if now.public_url_matches { " Pairing links use it." } else { "" };
            format!("Serving {url} -> {}.{links}", now.target)
        }
        TailnetState::Conflict => {
            let served = now.served_target.as_deref().unwrap_or("something else");
            format!("{url} already serves {served}. \"boite-core tailscale on --replace\" takes it over.")
        }
        TailnetState::Error => "The tailscale CLI did not answer as expected.".into(),
    };
    let detail = now.detail.map(|detail| format!(" ({})", word(&detail))).unwrap_or_default();
    let page = now.action_url.as_ref().map(|page| format!("\nOpen {page}")).unwrap_or_default();
    format!("{said}{detail}{page}")
}
