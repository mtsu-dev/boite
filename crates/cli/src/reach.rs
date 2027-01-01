//! Which core a command speaks to, and for whom.

use crate::{
    args::Args,
    boite::{family, no_thread},
};
use anyhow::{Context, Result, anyhow, bail};
use api::{
    PROTOCOL, ThreadId,
    agent::env as names,
    browser::BoiteosThread,
    core::{Hello, Named, Principal},
};
use boite_core::web;
use client::Client;
use serde::Deserialize;
use serde_json::Value;
use std::{
    env, fs,
    io::{self, ErrorKind, IsTerminal as _},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};

/// The token of a core on another machine. It is not an option: a list of processes shows those.
const TOKEN: &str = "BOITE_TOKEN";

/// The name of a command that nobody typed, which the core keeps on what it sends.
pub const SCRIPT: &str = "script";

/// The families that speak for a conversation. Without one, that is said before any core is looked for.
const OF_A_CONVERSATION: &[&str] = &[
    "where",
    "status",
    "delegate",
    "workflow",
    "ask",
    "show",
    "diff",
    "browse",
    "open",
    "attach",
    "proof",
    "view",
    "preview",
    "preview-close",
    "design",
    "browser",
    "desktop",
    "device",
    "window",
    "pr",
    "secret",
    "task",
    "todo",
    "report",
];

/// The core that is spoken to, and the conversation that is spoken for.
pub struct Reach {
    pub client: Client,
    /// Who the core takes this for, whatever it was given.
    pub principal: Principal,
    /// Whether an agent runs the command, for its own conversation and no other.
    pub is_agent: bool,
    pub thread: Option<ThreadId>,
}

/// Whether what runs this gave it the core, the token and the conversation of an agent.
pub fn is_agent() -> bool {
    token().is_some() && [names::URL, names::THREAD].iter().all(|name| given(name).is_some())
}

fn given(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// Where BoiteOS says that this runs, or nothing on another machine.
pub fn boiteos() -> Option<BoiteosThread> {
    Some(BoiteosThread { thread: given("BOITEOS_THREAD")?, project: given("BOITEOS_PROJECT")? })
}

/// The token of the agent that runs this.
fn token() -> Option<String> {
    given(names::TOKEN).or_else(|| given(names::PASS))
}

/// What only one of the two may run is refused before any core is looked for.
fn may_run(called: &str) -> Result<()> {
    let is_inside = given(names::URL).is_some() || token().is_some();
    match called {
        "mcp" if !is_agent() => {
            bail!("boite mcp requires the thread-bound agent environment; owner credential fallback is disabled")
        }
        "journal-check" if is_inside || given(names::THREAD).is_some() => {
            bail!("boite journal-check is owner-only outside the agent environment")
        }
        // The script of a wake may still have the conversation of its job, which alone makes no agent.
        "threads job-wake" if is_inside => {
            bail!("boite threads job-wake is owner-only outside the agent environment: BoiteOS runs it as the owner")
        }
        _ => Ok(()),
    }
}

/// Another connection for the same agent, which its end can close while the first goes on.
pub async fn again() -> Result<Client> {
    let url = given(names::URL).context("no core")?;
    Ok(open(&url, &token().context("no token")?, true).await?.0)
}

pub async fn reach(args: &Args, called: &str) -> Result<Reach> {
    may_run(called)?;
    let own = given(names::THREAD);
    let asked = args.own("--thread");
    let read = |id: String| id.parse().map_err(anyhow::Error::msg);
    if let (Some(url), Some(token), Some(own)) = (given(names::URL), token(), own.clone()) {
        // Here the option names the one whose model changes. The one that asks is still this one.
        let is_target = called == "thread model";
        if let Some(asked) = asked.filter(|asked| *asked != own && !is_target) {
            bail!("this CLI speaks for thread {own}, not thread {asked}");
        }
        if args.has("--core") {
            bail!("this CLI speaks for thread {own} on its own core; --core is for a terminal");
        }
        let (client, principal) = open(&url, &token, true).await?;
        return Ok(Reach { client, principal, is_agent: true, thread: Some(read(own)?) });
    }
    let thread = asked.or(own).map(read).transpose()?;
    let elsewhere = match args.text("--core") {
        Some(core) => {
            let token = given(TOKEN).context("--core needs the token in BOITE_TOKEN")?;
            Some((far(core)?, token))
        }
        None => None,
    };
    if thread.is_none() && OF_A_CONVERSATION.contains(&family(called)) {
        bail!("{}", no_thread(args, called));
    }
    let (url, token) = elsewhere.map_or_else(|| near(args), Ok)?;
    let (client, principal) = open(&url, &token, false).await?;
    Ok(Reach { client, principal, is_agent: false, thread })
}

/// What a command calls itself. As its owner with nobody at a terminal, it is a script: what it sends says so.
///
/// Nothing is asked for an agent: on Windows, to ask whether an input is a terminal waits for whoever reads it, and
/// `boite mcp` always does. That is why the input comes last for the owner.
fn name(is_agent: bool) -> &'static str {
    let is_typed = || io::stderr().is_terminal() || io::stdout().is_terminal() || io::stdin().is_terminal();
    if is_agent || is_typed() { "cli" } else { SCRIPT }
}

async fn open(url: &str, token: &str, is_agent: bool) -> Result<(Client, Principal)> {
    let named = Named { name: name(is_agent).into(), version: env!("CARGO_PKG_VERSION").into(), device: None };
    let hello = Hello {
        token: Some(token.into()),
        grant: None,
        nonce: None,
        device: None,
        ticket: None,
        protocol_version: PROTOCOL,
        client: named,
        accepts: vec![],
    };
    let open = async {
        if url.starts_with("http://") {
            return Client::open(url, &hello).await;
        }
        Client::over(web::connect(&url.parse()?, None).await?, url, &hello).await
    };
    let open = async { open.await.map(|(client, welcome, _)| (client, welcome.principal)) };
    open.await.map_err(|error| {
        let (told, why) = (format!("no core answers at {url}"), format!("{error:#}"));
        if why.starts_with(&told) { error } else { anyhow!("{told}: {why}") }
    })
}

/// The address of a core elsewhere. The token goes with the first message: in the clear only where the way is private.
fn far(core: &str) -> Result<String> {
    let expected = || format!("--core: expected a URL such as https://host:3773, got {core}");
    let (scheme, rest) = core.split_once("://").with_context(expected)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() {
        bail!("{}", expected());
    }
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    if scheme != "https" && !(scheme == "http" && is_private(name)) {
        bail!("--core: expected https://, or http:// on loopback or a Tailscale address, got {core}");
    }
    Ok(format!("{scheme}://{host}"))
}

/// This machine, and the addresses that Tailscale gives, whose links are encrypted.
fn is_private(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse() {
        Ok(IpAddr::V4(at)) => at.is_loopback() || (at.octets()[0] == 100 && at.octets()[1] & 0xc0 == 64),
        Ok(IpAddr::V6(at)) => at == Ipv6Addr::LOCALHOST || at.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
        Err(_) => host.eq_ignore_ascii_case("localhost"),
    }
}

/// The core of this machine.
fn near(args: &Args) -> Result<(String, String)> {
    let is_dev = args.text("--channel") == Some("dev");
    at(&client::folder::data(args.text("--data-dir").map(Path::new), is_dev)?, "")
}

/// Whoever may read this file of a core is its owner.
#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    host: String,
    port: u16,
    token: String,
}

/// The core of a data folder, and what lets its owner in. `then` ends the sentence when none has run there.
pub fn at(folder: &Path, then: &str) -> Result<(String, String)> {
    let file = folder.join("core.json");
    let named = file.display();
    let text = fs::read(&file).map_err(|error| match error.kind() {
        ErrorKind::NotFound => anyhow!("no core has run on {}: {named} does not exist{then}", folder.display()),
        _ => anyhow!("{named} cannot be read: {error}"),
    })?;
    let record: Value = serde_json::from_slice(&text).ok().with_context(|| format!("{named} is not JSON"))?;
    let record = api::from_value(&record).ok().filter(|record: &Record| !record.token.is_empty());
    let Record { host, port, token } = record.with_context(|| format!("{named} has no port or no token"))?;
    // One that listens on every address does so on this one.
    let host = host.parse::<IpAddr>().ok().filter(|host| !host.is_unspecified()).unwrap_or(Ipv4Addr::LOCALHOST.into());
    Ok((format!("http://{}", SocketAddr::new(host, port)), token))
}

#[cfg(test)]
mod tests {
    use super::far;

    #[test]
    fn a_token_goes_in_the_clear_only_where_the_way_is_private() {
        for (core, url) in [
            ("https://host.example:3773/x", "https://host.example:3773"),
            ("http://localhost:3773", "http://localhost:3773"),
            ("http://100.101.1.2:3773", "http://100.101.1.2:3773"),
            ("http://[fd7a:115c:a1e0::1]:3773", "http://[fd7a:115c:a1e0::1]:3773"),
        ] {
            assert_eq!(far(core).unwrap(), url);
        }
        for core in ["http://192.0.2.10:3773", "http://100.128.0.1:1", "http://host.example", "ftp://localhost", "host"]
        {
            assert!(far(core).unwrap_err().to_string().starts_with("--core: expected"), "{core}");
        }
    }
}
