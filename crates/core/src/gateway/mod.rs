//! The gateway of the owner's subscriptions: agents ask it for their models, with its key, and need no sign-in.
//!
//! [`of`] says which one serves an agent now, and [`Gateway::lead`] what that agent starts with to go through it.
//! Nothing else knows that there is a gateway but what reads its [models](models) and its quotas. An agent at work
//! keeps the way it was started with: what it starts with is compared before each turn, and another way is another
//! process.

pub mod dsh;
mod hand;
pub mod local;
mod models;
mod offer;
mod opencode;
pub mod quotas;

use crate::{
    App,
    accounts::{self, share},
    disk::write_whole,
    error::{Error, Result, log, refuse},
    limits::Haste,
    policy,
    providers::Provider,
    router::{Ctx, Routes},
    settings::{set, settings},
    store::{Db, Tx},
    token, web,
};
use agents::{Env, Session};
use api::{
    Method,
    gateway::{Configure, ConfigureParams, Move, MovePlan, Quotas, SetEnabled, SetEnabledParams},
    policy::Rule,
    settings::{ProxyKind, ProxyMode, Settings, SubscriptionProxy},
};
use hyper::{Request, StatusCode, header::AUTHORIZATION};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{ops::Deref, path::Path};

/// The key is here alone: the settings, which every client reads, say nothing of it.
pub const KEY: &str = "gateway.key";
/// What a gateway that asks for no key is told.
const NO_KEY: &str = "boite-subscription-proxy";
/// The variable that agents read the key from, where their configuration names one. A command line would show it.
const KEY_VARIABLE: &str = "BOITE_SUBSCRIPTION_PROXY_KEY";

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
    /// The core asks for it.
    Dsh,
}

/// What to set for an agent.
type Variables = Vec<(&'static str, String)>;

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
    Ok(address(db)?.zip(way).map(|(to, way)| Gateway { to, way }))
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
        ("dsh", _) if kind == ProxyKind::Douane => Some(Way::Dsh),
        (_, "grok") if kind == ProxyKind::Douane => Some(Way::Grok),
        (_, "antigravity") if kind == ProxyKind::Douane => Some(Way::Antigravity),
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
                "CLIProxyAPI does not accept the key Boite has for it. Give it another one in Settings > Providers."
                    .into()
            }
        }
    }

    fn key(&self) -> String {
        self.key.text.clone().unwrap_or_else(|| NO_KEY.into())
    }

    /// Asks it for a page, which gives nothing when it has none. `what` is what the page would do.
    async fn get(&self, page: &str, what: &str) -> Result<Option<Value>> {
        let name = self.name();
        let request = Request::get(format!("{}/{page}", self.api))
            .header(AUTHORIZATION, format!("Bearer {}", self.key()))
            .body(vec![])?;
        // Nothing of what it answers goes in an error: it can repeat the key.
        let answer = match self.is_here {
            true => web::here(request).await,
            false => web::send(request).await,
        };
        let Ok(answer) = answer else {
            return Err(Error::Unavailable(format!("{name} does not answer at the address in Settings > Providers.")));
        };
        match answer.status() {
            StatusCode::UNAUTHORIZED => Err(Error::Unavailable(self.refused())),
            StatusCode::NOT_FOUND => Ok(None),
            status => match serde_json::from_slice(answer.body()) {
                Ok(said) if status.is_success() => Ok(Some(said)),
                _ => Err(Error::Unavailable(format!("{name} {what} returned HTTP {}.", status.as_u16()))),
            },
        }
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

    /// Adds to what an agent starts with whatever sends it here. The last value of a variable counts.
    pub fn lead(&self, app: &App, db: &Db, provider: &Provider, session: &mut Session, env: &mut Env) -> Result<()> {
        let folder = app.dir.join("gateway");
        let set = match self.way {
            Way::Claude => self.lead_claude(),
            Way::Codex => {
                session.args.extend(self.codex().into_iter().flat_map(|value| ["--config".into(), value]));
                vec![(KEY_VARIABLE, self.key())]
            }
            Way::OpenCode | Way::OpenCode2 => {
                self.configure(&folder, self.offers(db)?, session, env)?;
                vec![(KEY_VARIABLE, self.key())]
            }
            Way::Grok => self.lead_grok(&folder),
            Way::Antigravity => self.lead_antigravity(&folder.join("antigravity"), provider)?,
            Way::Dsh => vec![],
        };
        env.extend(set.into_iter().map(|(name, value)| (name.into(), Some(value))));
        Ok(())
    }

    fn lead_claude(&self) -> Variables {
        let mut set = vec![
            ("ANTHROPIC_BASE_URL", self.root().into()),
            ("ANTHROPIC_AUTH_TOKEN", self.key()),
            ("ANTHROPIC_API_KEY", String::new()),
            // At another address than its own, Claude Code gives up its search of tools, the short names of its models
            // and an hour of cache. The gateway relays to that same API, on a subscription.
            ("_CLAUDE_CODE_ASSUME_FIRST_PARTY_BASE_URL", "1".into()),
            ("CLAUDE_CODE_PROMPT_CACHE_TTL", "1h".into()),
            // It would check that with a sign-in, which the gateway has instead.
            ("CLAUDE_CODE_SKIP_FAST_MODE_ORG_CHECK", "1".into()),
        ];
        if self.kind == ProxyKind::Douane {
            set.push(("ANTHROPIC_CUSTOM_HEADERS", "x-douane-model-catalog: claude".into()));
        }
        set
    }

    fn codex(&self) -> Vec<String> {
        let provider = "model_providers.boite_subscription_proxy";
        let mut config = vec![
            "model_provider=\"boite_subscription_proxy\"".to_string(),
            format!("{provider}.name=\"Subscription proxy\""),
            format!("{provider}.base_url={}", json!(self.api)),
            format!("{provider}.wire_api=\"responses\""),
            format!("{provider}.supports_websockets=true"),
            format!("{provider}.requires_openai_auth=false"),
            format!("{provider}.env_key=\"{KEY_VARIABLE}\""),
        ];
        if self.kind == ProxyKind::Douane {
            let models = json!(format!("{}/codex/models", self.api));
            config.push(format!("{provider}.model_catalog_url={models}"));
            config.push(format!("{provider}.http_headers={{\"x-douane-model-catalog\"=\"codex\"}}"));
        }
        config
    }

    fn lead_grok(&self, folder: &Path) -> Variables {
        let api = &self.api;
        vec![
            ("XAI_API_KEY", self.key()),
            ("GROK_MODELS_BASE_URL", api.clone()),
            // Its models under the names and in the order of xAI, whatever else the gateway has.
            ("GROK_MODELS_LIST_URL", format!("{api}/models?provider=xai&ids=upstream")),
            ("GROK_XAI_API_BASE_URL", api.clone()),
            ("GROK_CLI_CHAT_PROXY_BASE_URL", api.clone()),
            // It prefers a sign-in to a key, and would give that one to the gateway: it finds none here.
            ("GROK_AUTH_PATH", folder.join("grok-auth.json").to_string_lossy().into_owned()),
            ("GROK_CONFIG", json!({ "models": { "extra_headers": { "x-douane-provider": "xai" } } }).to_string()),
        ]
    }

    /// The way to sign in is a setting of its folder: it has one for the gateway, and that of the account stays as it
    /// is.
    fn lead_antigravity(&self, home: &Path, provider: &Provider) -> Result<Variables> {
        let settings = home.join("antigravity-acp/settings.json");
        if !settings.exists() {
            write_whole(&settings, r#"{"auth":{"type":"gateway"}}"#)?;
        }
        for missed in share::prepare(provider, home) {
            log!("the home of {} for the gateway does not have {}: {}", provider.name, missed.path, missed.message);
        }
        Ok(vec![
            ("GEMINI_HOME", home.to_string_lossy().into_owned()),
            ("AGY_LLM_GATEWAY_URL", self.root().into()),
            ("AGY_LLM_GATEWAY_API_KEY", self.key()),
        ])
    }
}
