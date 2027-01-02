//! What each agent starts with to go through the gateway.

use super::{Gateway, KEY_VARIABLE, Way};
use crate::{App, accounts, disk::write_whole, error::Result, providers::Provider, store::Db, token};
use agents::{Env, Session};
use api::settings::ProxyKind;
use serde_json::{Map, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

/// What to set for an agent.
type Variables = Vec<(&'static str, String)>;

impl Gateway {
    /// Adds to what an agent starts with whatever sends it here. The last value of a variable counts.
    pub fn lead(&self, app: &App, db: &Db, provider: &Provider, session: &mut Session, env: &mut Env) -> Result<()> {
        let folder = app.dir.join("subscription-proxy");
        let set = match self.way {
            Way::Claude => {
                session.window = session.asked_model().map_or(Ok(None), |model| self.window(db, model))?;
                self.lead_claude()
            }
            Way::Codex => {
                session
                    .args
                    .extend(self.codex(self.has_catalog(db)?).into_iter().flat_map(|value| ["--config".into(), value]));
                vec![(KEY_VARIABLE, self.key())]
            }
            Way::OpenCode | Way::OpenCode2 => {
                self.configure(self.offers(db)?, session, env);
                vec![(KEY_VARIABLE, self.key())]
            }
            Way::Grok => self.lead_grok(&folder),
            Way::Antigravity => self.lead_antigravity(app, &folder.join("antigravity"), provider)?,
            Way::Muse => self.lead_muse(&folder.join("muse"))?,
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

    fn codex(&self, has_catalog: bool) -> Vec<String> {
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
        if has_catalog {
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

    /// The way to sign in is a setting of its folder: it has one for each gateway, and that of the account stays as it
    /// is.
    fn lead_antigravity(&self, app: &App, homes: &Path, provider: &Provider) -> Result<Variables> {
        let home = homes.join(name_of(self.root()));
        let file = home.join("antigravity-acp/settings.json");
        let mut settings: Map<_, _> =
            fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        if settings.get("auth").is_none_or(|auth| auth["type"] != "gateway") {
            settings.insert("auth".into(), json!({ "type": "gateway" }));
            write_whole(&file, serde_json::to_string(&settings)?)?;
        }
        accounts::share_with(app, provider, "for the gateway", &home);
        Ok(vec![
            ("GEMINI_HOME", home.to_string_lossy().into_owned()),
            ("AGY_LLM_GATEWAY_URL", self.root().into()),
            ("AGY_LLM_GATEWAY_API_KEY", self.key()),
        ])
    }

    /// Its server reads an address from its settings alone. Those of the account, and its login, stay as they are.
    fn lead_muse(&self, homes: &Path) -> Result<Variables> {
        let api = format!("{}/muse-code", self.root());
        let home = homes.join(name_of(&api));
        let file = home.join("muse/settings.json");
        if !file.exists() {
            let to = json!({ "schema_version": 1, "endpoint_transport": { "base_url": api, "auth": "bearer" } });
            write_whole(&file, to.to_string())?;
        }
        // It prefers this key to a login.
        Ok(vec![("XDG_CONFIG_HOME", home.to_string_lossy().into_owned()), ("META_API_KEY", self.key())])
    }
}

/// The folder of a gateway among those of the others.
fn name_of(address: &str) -> String {
    let mut name = token::hex(Sha256::digest(address));
    name.truncate(24);
    name
}
