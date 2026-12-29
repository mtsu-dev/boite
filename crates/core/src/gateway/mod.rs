//! The gateway of the owner's subscriptions: agents ask it for their models, with its key, and need no sign-in.
//!
//! [`of`] says which one serves an agent now, and [`Gateway::lead`] what that agent starts with to go through it.
//! Nothing else knows that there is a gateway but what reads its [models](models) and its quotas. An agent at work
//! keeps the way it was started with: what it starts with is compared before each turn, and another way is another
//! process. Another [key](KEYS) alone is one too, but for an agent that left something running: that one goes on with
//! the key it has until the gateway refuses it.

pub mod dsh;
mod hand;
mod lead;
pub mod local;
mod models;
mod offer;
mod opencode;
pub mod quotas;

pub use models::check;

use crate::{
    App, accounts,
    error::{Error, Result, refuse},
    limits::Haste,
    policy,
    providers::Provider,
    router::{Ctx, Routes},
    settings::{set, settings},
    store::{Db, Tx},
    token, web,
};
use agents::Protocol;
use anyhow::ensure;
use api::{
    Method,
    gateway::{Configure, ConfigureParams, Logo, Move, MovePlan, Quotas, SetEnabled, SetEnabledParams},
    policy::Rule,
    settings::{ProxyKind, ProxyMode, Settings, SubscriptionProxy},
};
use bytes::Bytes;
use hyper::{
    Method as Verb, Request, Response,
    header::{ACCEPT, AUTHORIZATION},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{ops::Deref, time::Duration};

/// The key is here alone: the settings, which every client reads, say nothing of it.
pub const KEY: &str = "gateway.key";
/// What a gateway that asks for no key is told.
const NO_KEY: &str = "boite-subscription-proxy";
/// The variable that agents read the key from, where their configuration names one. A command line would show it.
const KEY_VARIABLE: &str = "BOITE_SUBSCRIPTION_PROXY_KEY";
const MUSE: &str = "muse";
/// Every variable that holds the key, in one agent or another.
pub const KEYS: [&str; 5] =
    ["ANTHROPIC_AUTH_TOKEN", KEY_VARIABLE, "XAI_API_KEY", "AGY_LLM_GATEWAY_API_KEY", "META_API_KEY"];
/// What an agent of the gateway finds in its environment, and everything it starts with it.
pub const VARIABLES: [&str; 2] = ["BOITE_SUBSCRIPTION_PROXY_URL", KEY_VARIABLE];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Key {
    text: Option<String>,
    /// Another one with each key: it says that the key changed, and nothing of it.
    revision: String,
}

/// How an agent is told where its models are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Claude,
    Codex,
    OpenCode,
    OpenCode2,
    Grok,
    Antigravity,
    Muse,
    /// The core asks for it.
    Dsh,
}

/// Where the gateway of the settings is, and what it is asked with.
pub struct Address {
    kind: ProxyKind,
    /// Its API, up to `/v1`.
    api: String,
    /// It runs on this machine, and is no part of the internet.
    is_here: bool,
    key: Key,
}

/// The one that serves an agent.
pub struct Gateway {
    to: Address,
    way: Way,
}

impl Deref for Gateway {
    type Target = Address;

    fn deref(&self) -> &Address {
        &self.to
    }
}

pub use hand::TOKEN;

pub fn routes(routes: &mut Routes) {
    routes.write::<Configure>(configure);
    routes.write::<SetEnabled>(|tx, SetEnabledParams { enabled }| {
        let Some(proxy) = settings(tx)?.subscription_proxy else {
            refuse!(
                { "field": "subscriptionProxy" },
                "no subscription proxy is configured: the owner sets one up in Settings > Providers > Subscription proxy"
            );
        };
        save(tx, &SubscriptionProxy { enabled, ..proxy })
    });
    routes.call::<MovePlan, _>(|ctx, asked| async move { hand::plan(ctx, asked) });
    routes.call::<Move, _>(hand::hand);
    routes.call::<Quotas, _>(|Ctx { app, caller, .. }, asked| async move {
        let haste = Haste::of(caller, Quotas::NAME, asked.refresh)?;
        quotas::read(app, haste).await?;
        app.read(|view| quotas::kept(view))
    });
    routes.read::<Logo>(quotas::logo);
}

fn configure(tx: &mut Tx, ConfigureParams { subscription_proxy, key }: ConfigureParams) -> Result<Settings> {
    let mut is_new = false;
    if let Some(text) = key {
        if !text.as_ref().is_none_or(|text| is_key(text)) {
            return Err(Error::Invalid("The key must be a token without spaces.".into()));
        }
        if text.is_some() {
            policy::check(Rule::Gateway)?;
        }
        is_new = tx.document::<Key>(KEY)?.text != text;
        if is_new {
            tx.put_document(KEY, &Key { text, revision: token::new() })?;
        }
    }
    let settings = save(tx, &subscription_proxy)?;
    if is_new {
        changed(tx, None, Some(&subscription_proxy))?;
    }
    Ok(settings)
}

fn is_key(text: &str) -> bool {
    (1..=4096).contains(&text.len()) && !text.contains(|c: char| c.is_ascii_control() || c.is_whitespace())
}

fn save(tx: &mut Tx, proxy: &SubscriptionProxy) -> Result<Settings> {
    set(tx, Map::from_iter([("subscriptionProxy".into(), json!(proxy))]))
}

/// The gateway is another one: those it served or serves now may be signed in no more, or at last, and have other
/// models.
pub fn changed(tx: &mut Tx, before: Option<&SubscriptionProxy>, now: Option<&SubscriptionProxy>) -> Result<()> {
    accounts::review(tx, |provider| way(before, provider).is_some() || way(now, provider).is_some())?;
    quotas::tell(tx).map(drop)
}

/// The gateway that serves an agent now, if one does.
pub fn of(db: &Db, provider: &Provider) -> Result<Option<Gateway>> {
    let way = way(settings(db)?.subscription_proxy.as_ref(), provider);
    // Meta's plan pays for Muse alone, and not every gateway has it.
    let way = if way == Some(Way::Muse) && !quotas::has_muse(db)? { None } else { way };
    Ok(address(db)?.zip(way).map(|(to, way)| Gateway { to, way }))
}

/// The same before an agent says what it can: a gateway that was never asked may have a plan for Muse.
pub async fn find(app: &'static App, provider: &Provider) -> Result<Option<Gateway>> {
    if provider.id == MUSE {
        quotas::read(app, Haste::Look).await?;
    }
    app.read(|view| of(view, provider))
}

/// Whether an agent has no login of its own, and runs through a gateway or not at all.
pub fn is_needed(provider: &Provider) -> bool {
    provider.protocol == Some(Protocol::Dsh)
}

/// The gateway of the settings, if it is on.
fn address(db: &Db) -> Result<Option<Address>> {
    let Some(proxy) = settings(db)?.subscription_proxy.filter(|proxy| proxy.enabled) else { return Ok(None) };
    let root = proxy.base_url.0.trim_end_matches("/v1").trim_end_matches('/');
    let is_here = proxy.mode == Some(ProxyMode::Local);
    Ok(Some(Address { kind: proxy.kind, api: format!("{root}/v1"), is_here, key: db.document(KEY)? }))
}

pub fn name(kind: ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Douane => "Douane",
        ProxyKind::CliProxyApi => "CLIProxyAPI",
    }
}

fn way(proxy: Option<&SubscriptionProxy>, provider: &Provider) -> Option<Way> {
    let kind = proxy.filter(|proxy| proxy.enabled)?.kind;
    match (&*provider.speaks, &*provider.id) {
        ("claude-sdk", _) => Some(Way::Claude),
        ("codex-appserver", _) => Some(Way::Codex),
        (_, "opencode") => Some(Way::OpenCode),
        (_, "opencode-v2") => Some(Way::OpenCode2),
        // Only Douane lists models as Grok reads them, and speaks the API of Gemini.
        (_, "grok") if kind == ProxyKind::Douane => Some(Way::Grok),
        (_, "antigravity") if kind == ProxyKind::Douane => Some(Way::Antigravity),
        (_, MUSE) if kind == ProxyKind::Douane => Some(Way::Muse),
        ("dsh", _) if kind == ProxyKind::Douane => Some(Way::Dsh),
        _ => None,
    }
}

impl Address {
    /// How the names begin of the models that it adds to those of an agent.
    pub fn prefix(&self) -> String {
        format!("{}/", self.id())
    }

    /// Its name in a configuration.
    fn id(&self) -> &'static str {
        match self.kind {
            ProxyKind::Douane => "douane",
            ProxyKind::CliProxyApi => "cliproxyapi",
        }
    }

    pub fn name(&self) -> &'static str {
        name(self.kind)
    }

    /// What tells it from any other, and from itself with another key.
    pub fn route(&self) -> String {
        format!("{} {} {}", self.name(), self.api, self.key.revision)
    }

    /// What to do when it does not take the key.
    pub fn refused(&self) -> String {
        match self.kind {
            ProxyKind::Douane => "Douane requires a valid client API key (HTTP 401). Set it in the subscription proxy \
                                  settings. In local mode, remove the saved key to let Boite create one."
                .into(),
            ProxyKind::CliProxyApi => {
                "CLIProxyAPI does not accept the key Boite has for it (HTTP 401). Give it another one in Settings > \
                 Providers."
                    .into()
            }
        }
    }

    fn key(&self) -> String {
        self.key.text.clone().unwrap_or_else(|| NO_KEY.into())
    }

    /// Asks it for a page. Nothing of what it answers may go in an error: it can repeat the key.
    async fn ask(
        &self,
        method: Verb,
        address: String,
        patience: Duration,
        largest: usize,
    ) -> anyhow::Result<Response<Bytes>> {
        let request = Request::builder()
            .method(method)
            .uri(address)
            .header(AUTHORIZATION, format!("Bearer {}", self.key()))
            .header(ACCEPT, "application/json")
            .body(vec![])?;
        let answer = match self.is_here {
            true => web::member(request, patience, largest).await?,
            false => web::whole(web::open(request), patience, largest).await?,
        };
        // The key goes nowhere but where its owner sent it.
        ensure!(!answer.status().is_redirection(), "it sends elsewhere");
        Ok(answer)
    }

    fn root(&self) -> &str {
        self.api.trim_end_matches("/v1")
    }
}

impl Gateway {
    /// Whether its accounts pay for all that the agent does. OpenCode still has models of its own.
    pub fn pays(&self) -> bool {
        !matches!(self.way, Way::OpenCode | Way::OpenCode2)
    }
}
