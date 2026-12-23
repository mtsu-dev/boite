//! The commands of `boite-core` for a machine with no window: what the settings of the app do there, asked of the core
//! that already runs on a data folder, as its owner.

use anyhow::{Context, Result, anyhow, bail};
use api::{
    Empty, Method,
    accounts::{self, Account, CheckParams},
    devices::{
        EnableParams, Pair, PairParams, Role, Tailnet, TailnetDisable, TailnetEnable, TailnetState, TailnetStatus,
    },
    group::{self, Group, JoinParams, NameParams},
    providers,
};
use client::Client;
use futures_util::future::join_all;
use serde::Deserialize;
use std::{
    fs,
    io::{ErrorKind, Read, stdin},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    process::ExitCode,
};
use tokio::runtime::Builder;

/// The options of the core that a value follows.
const VALUED: [&str; 5] = ["--public-url", "--port", "--host", "--data-dir", "--channel"];

/// The command of that name, if it is one of these. The answer alone goes to where a script reads it.
pub fn run(name: &str, typed: &[&str]) -> Option<ExitCode> {
    let runtime = || Ok::<_, anyhow::Error>(Builder::new_current_thread().enable_all().build()?);
    let done = match name {
        "pair" => runtime().and_then(|runtime| runtime.block_on(pair(typed))),
        "accounts" => runtime().and_then(|runtime| runtime.block_on(accounts(typed))),
        "group" => runtime().and_then(|runtime| runtime.block_on(group(typed))),
        "tailscale" => runtime().and_then(|runtime| runtime.block_on(tailscale(typed))),
        _ => return None,
    };
    Some(done.unwrap_or_else(|error| {
        eprintln!("boite-core {name}: {error:#}");
        ExitCode::FAILURE
    }))
}

/// Whoever may read this file of a core is its owner.
#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    host: String,
    port: u16,
    token: String,
}

/// Opens the core that runs on a data folder.
pub async fn connect(folder: &Path) -> Result<Client> {
    let file = folder.join("core.json");
    let named = file.display();
    let text = fs::read(&file).map_err(|error| match error.kind() {
        ErrorKind::NotFound => {
            anyhow!("no core has run on {}: {named} does not exist. Start the core first.", folder.display())
        }
        _ => anyhow!("{named} cannot be read: {error}"),
    })?;
    let record: serde_json::Value = serde_json::from_slice(&text).with_context(|| format!("{named} is not JSON"))?;
    let record = serde_json::from_value(record).ok().filter(|record: &Record| !record.token.is_empty());
    let Record { host, port, token } = record.with_context(|| format!("{named} has no port or no token"))?;
    // One that listens on every address does so on this one.
    let host = host.parse::<IpAddr>().ok().filter(|host| !host.is_unspecified()).unwrap_or(Ipv4Addr::LOCALHOST.into());
    let url = format!("http://{}", SocketAddr::new(host, port));
    let (client, ..) = Client::connect(&url, &token, "cli")
        .await
        .with_context(|| format!("no core answers at {url}, the address {named} names"))?;
    Ok(client)
}

/// The core that the options name.
async fn opened(typed: &[&str]) -> Result<Client> {
    let value = |name: &str| typed.iter().position(|option| *option == name).map(|at| typed.get(at + 1).copied());
    let folder = match value("--data-dir") {
        Some(folder) => Some(folder.filter(|folder| !folder.starts_with("--")).context("--data-dir expects a path")?),
        None => None,
    };
    let is_dev = match value("--channel") {
        None | Some(Some("stable")) => false,
        Some(Some("dev")) => true,
        Some(other) => bail!("--channel expects stable or dev, got {}", other.unwrap_or("(nothing)")),
    };
    connect(&client::folder::data(folder.map(Path::new), is_dev)?).await
}

async fn ask<M: Method>(client: &Client, params: M::Params) -> Result<M::Answer> {
    client.call::<M>(&params).await.map_err(|problem| anyhow!(problem.message))
}

/// What is left of a line without the options and their values.
fn words<'a>(typed: &[&'a str]) -> Vec<&'a str> {
    let is_value = |at: usize| at > 0 && VALUED.contains(&typed[at - 1]);
    typed
        .iter()
        .enumerate()
        .filter(|(at, word)| !word.starts_with("--") && !is_value(*at))
        .map(|(_, word)| *word)
        .collect()
}

/// A link that lets one device in, or with `--owner` another computer of the owner.
async fn pair(typed: &[&str]) -> Result<ExitCode> {
    let role = if typed.contains(&"--owner") { Role::Owner } else { Role::Device };
    let link = ask::<Pair>(&opened(typed).await?, PairParams { role }).await?;
    println!("{}", link.url);
    let role = if role == Role::Owner { "owner" } else { "device" };
    eprintln!("pairing link for the {role} role, good for one use until {}", link.expires_at.iso());
    Ok(ExitCode::SUCCESS)
}

/// The accounts of the agents, and whether each is signed in. `--refresh` looks again for those that were made since
/// the core started, and asks each agent anew: a file of credentials alone does not undo a refusal.
async fn accounts(typed: &[&str]) -> Result<ExitCode> {
    let client = opened(typed).await?;
    let mut list = ask::<accounts::List>(&client, Empty {}).await?;
    if typed.contains(&"--refresh") {
        ask::<providers::Reload>(&client, Empty {}).await?;
        let found = ask::<accounts::List>(&client, Empty {}).await?;
        // A check that fails leaves its account in error, which the list then shows.
        let checks = found.iter().map(|account| CheckParams { account_id: account.id, refresh: true });
        join_all(checks.map(|check| ask::<accounts::Check>(&client, check))).await;
        list = ask::<accounts::List>(&client, Empty {}).await?;
    }
    if typed.contains(&"--json") {
        println!("{}", serde_json::to_string(&list)?);
    } else if list.is_empty() {
        println!("no agent account: install an agent, or sign in with its CLI and run boite-core accounts --refresh");
    }
    for Account { provider_id, status, label, identity, .. } in list.iter().filter(|_| !typed.contains(&"--json")) {
        let identity = identity.as_ref().map(|identity| format!(" ({identity})")).unwrap_or_default();
        println!("{provider_id}\t{}\t{label}{identity}", crate::boite::word(&status));
    }
    Ok(ExitCode::SUCCESS)
}

async fn group(typed: &[&str]) -> Result<ExitCode> {
    let words = words(typed);
    let (action, value) = (words.first().copied().unwrap_or("status"), words.get(1).copied());
    // Refused before anything else: one that is typed stays in the list of processes and in the history of the shell,
    // and lets whoever reads it join first.
    if action == "join" && value.is_some() {
        bail!(
            "group join takes no argument: give the invitation on its standard input, so it stays out of the process list"
        );
    }
    let client = opened(typed).await?;
    let group = match action {
        "status" => ask::<group::Get>(&client, Empty {}).await?,
        "create" => {
            let name = value.context("group create expects a name")?.into();
            Some(ask::<group::Create>(&client, NameParams { name }).await?)
        }
        "invite" => {
            println!("{}", ask::<group::Invite>(&client, Empty {}).await?.invite);
            return Ok(ExitCode::SUCCESS);
        }
        "join" => {
            let mut invite = String::new();
            stdin().read_to_string(&mut invite)?;
            let invite = invite.trim();
            if invite.is_empty() {
                bail!(
                    "group join reads the invitation \"group invite\" printed on a machine of the group from its standard input"
                );
            }
            Some(ask::<group::Join>(&client, JoinParams { invite: invite.into() }).await?)
        }
        "leave" => {
            ask::<group::Leave>(&client, Empty {}).await?;
            None
        }
        other => bail!("group expects status, create, invite, join or leave, got {other}"),
    };
    match group {
        Some(group) => print!("{}", roster(&group)),
        None => println!("this machine belongs to no group"),
    }
    Ok(ExitCode::SUCCESS)
}

fn roster(group: &Group) -> String {
    let counted = |count: usize, noun: &str| format!("{count} {noun}{}", if count == 1 { "" } else { "s" });
    let (machines, devices) = (counted(group.cores.len(), "machine"), counted(group.devices.len(), "device"));
    let mut lines = format!("group {}, {machines}, {devices}\n", group.name);
    for core in &group.cores {
        let mark = if core.core_id == group.own { '*' } else { ' ' };
        lines += &format!("  {mark} {}  {}\n", core.name, core.addresses.join(" "));
    }
    lines
}

/// `on` takes the address of the tailnet from what it leads to only with `--replace`.
async fn tailscale(typed: &[&str]) -> Result<ExitCode> {
    let action = typed.first().copied().filter(|word| !word.starts_with("--")).unwrap_or("status");
    if !["status", "on", "off"].contains(&action) {
        bail!("tailscale takes status, on or off, got {action}");
    }
    let client = opened(typed).await?;
    let status = match action {
        "on" => ask::<TailnetEnable>(&client, EnableParams { replace: typed.contains(&"--replace") }).await?,
        "off" => ask::<TailnetDisable>(&client, Empty {}).await?,
        _ => ask::<TailnetStatus>(&client, Empty {}).await?,
    };
    println!("{}", standing(&status));
    let is_usable = matches!(status.state, TailnetState::On | TailnetState::Off);
    Ok(if is_usable { ExitCode::SUCCESS } else { ExitCode::from(2) })
}

fn standing(status: &Tailnet) -> String {
    let url = status.url.as_deref().unwrap_or_default();
    let mut line = match status.state {
        TailnetState::Missing => "Tailscale is not installed on this machine.".into(),
        TailnetState::Stopped => "Tailscale is installed but not connected. Connect it, then try again.".into(),
        TailnetState::NeedsLogin => "Tailscale is signed out. Sign in, then try again.".into(),
        TailnetState::HttpsDisabled => {
            "HTTPS certificates are off for this tailnet. Turn on MagicDNS and HTTPS in the \
             admin console (DNS page)."
                .into()
        }
        TailnetState::Off => format!("Ready: {url} is not served. Run \"boite-core tailscale on\"."),
        TailnetState::On => {
            let used = if status.public_url_matches { " Pairing links use it." } else { "" };
            format!("Serving {url} -> {}.{used}", status.target)
        }
        TailnetState::Conflict => {
            let other = status.served_target.as_deref().unwrap_or_default();
            format!("{url} already serves {other}. \"boite-core tailscale on --replace\" takes it over.")
        }
        TailnetState::Error => "The tailscale CLI did not answer as expected.".into(),
    };
    if let Some(detail) = &status.detail {
        line += &format!(" ({})", crate::boite::word(detail));
    }
    if let Some(page) = &status.action_url {
        line += &format!("\nOpen {page}");
    }
    line
}
