//! The models of a gateway: what it lists, which of them an agent is offered, and how they join those the agent has.

use super::{Address, Gateway, Way, dsh::sources, offer::Offer};
use crate::{
    App,
    error::{Error, Result, refuse},
    providers::Provider,
    store::Db,
};
use agents::claude::{canonical, start};
use api::{providers::Model, settings::ProxyKind};
use http_body_util::LengthLimitError;
use hyper::{Method, StatusCode, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const DOCUMENT: &str = "gateway.models";

const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: usize = 4 << 20;
const MOST: usize = 10_000;

/// Its last list, and whose it is.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Listed {
    route: String,
    offers: Vec<Offer>,
    /// It also has them as Codex reads them, under the names that Codex gives them. An older one does not.
    has_catalog: bool,
}

/// Whose a model is. A proprietary one runs in the agent of its vendor alone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Vendor {
    Anthropic,
    OpenAi,
    Google,
    XAi,
    Meta,
}

/// What a gateway puts before the name of a model to say where it goes.
const ROUTES: [(&str, Vendor); 10] = [
    ("claude", Vendor::Anthropic),
    ("anthropic", Vendor::Anthropic),
    ("codex", Vendor::OpenAi),
    ("openai", Vendor::OpenAi),
    ("chatgpt", Vendor::OpenAi),
    ("gemini", Vendor::Google),
    ("google", Vendor::Google),
    ("xai", Vendor::XAi),
    ("grok", Vendor::XAi),
    ("muse", Vendor::Meta),
];

/// What an older gateway, which says nothing of its APIs, has in the name of a model for each of them.
const CLAUDE: [&str; 5] = ["claude", "opus", "sonnet", "haiku", "fable"];
const CODEX: [&str; 2] = ["gpt", "codex"];

/// Those that anybody may serve, whatever else is in their name.
const OPEN: [&str; 8] = ["gpt-oss", "kimi", "qwen", "llama", "deepseek", "mistral", "mixtral", "glm"];

fn away(why: &str) -> Error {
    Error::Unavailable(why.into())
}

/// Refuses an agent that runs through a gateway alone where none serves it.
pub fn check(db: &Db, provider: &Provider) -> Result<()> {
    if super::is_needed(provider) && super::of(db, provider)?.is_none() {
        refuse!(
            { "says": "douane-only", "name": provider.name, "providerId": provider.id },
            "{} runs only through Douane; turn it on in Settings to list its models",
            provider.name
        );
    }
    Ok(())
}

impl Gateway {
    /// Whether Boite reads its list. The others have it from the gateway themselves.
    pub fn lists(&self) -> bool {
        match self.way {
            Way::Claude | Way::Codex | Way::OpenCode | Way::OpenCode2 | Way::Dsh => true,
            Way::Grok | Way::Antigravity | Way::Muse => false,
        }
    }

    /// Asks it for its models, and keeps them.
    pub async fn list(&self, app: &'static App, provider: &Provider) -> Result<()> {
        let mut offers = Vec::<Offer>::new();
        for offer in self.rows().await?.iter().filter_map(Offer::of) {
            if offers.iter().all(|known| known.model.id != offer.model.id) {
                offers.push(offer);
            }
        }
        let asks = self.way == Way::Codex && self.kind == ProxyKind::Douane;
        let found = if asks { Some(self.finds_catalog().await) } else { None };
        let offers = app.write(|tx| {
            let has_catalog = found.map_or_else(|| self.has_catalog(tx), Ok)?;
            tx.put_document(DOCUMENT, &Listed { route: self.route(), offers, has_catalog })?;
            self.offers(tx)
        })?;
        let (name, is_empty) = (&provider.name, offers.is_none_or(|offers| offers.is_empty()));
        match self.way {
            Way::Claude | Way::Codex if is_empty => {
                Err(away(&format!("Subscription proxy listed no compatible models for {name}")))
            }
            Way::Dsh if is_empty => {
                Err(away(&format!("{} serves no DeepSeek V4 model or newer, which {name} runs on", self.name())))
            }
            _ => Ok(()),
        }
    }
}

impl Address {
    /// All that it lists, as it says it.
    pub(super) async fn rows(&self) -> Result<Vec<Value>> {
        let failed = |why: &str| away(&format!("Subscription proxy model discovery {why}"));
        let page = format!("{}/models", self.api);
        let answer = self.ask(Method::GET, page, PATIENCE, LARGEST).await.map_err(|error| {
            failed(match error.is::<LengthLimitError>() {
                true => "expected a bounded response",
                false => "could not reach the configured API URL",
            })
        })?;
        match answer.status() {
            StatusCode::UNAUTHORIZED => return Err(away(&self.refused())),
            status if !status.is_success() => return Err(failed(&format!("returned HTTP {}", status.as_u16()))),
            _ => {}
        }
        let said: Value = api::json::read(answer.body()).map_err(|_| failed("expected an OpenAI models response"))?;
        let rows = said["data"].as_array().filter(|rows| rows.len() <= MOST);
        rows.cloned().ok_or_else(|| failed("expected a bounded data array"))
    }
}

impl Gateway {
    /// Codex takes such a list instead of its own, and does not start with an address that has none.
    async fn finds_catalog(&self) -> bool {
        let page = format!("{}/codex/models", self.api);
        self.ask(Method::HEAD, page, Duration::from_secs(3), LARGEST).await.is_ok_and(|answer| {
            let kind = answer.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
            answer.status().is_success() && kind.is_some_and(|kind| kind.starts_with("application/json"))
        })
    }

    pub(super) fn has_catalog(&self, db: &Db) -> Result<bool> {
        let listed: Listed = db.document(DOCUMENT)?;
        Ok(listed.has_catalog && listed.route == self.route())
    }

    /// What this one offers its agent, unless it was never asked.
    pub(super) fn offers(&self, db: &Db) -> Result<Option<Vec<Offer>>> {
        let listed: Listed = db.document(DOCUMENT)?;
        if listed.route != self.route() {
            return Ok(None);
        }
        Ok(Some(listed.offers.into_iter().filter(|offer| self.is_offered(offer)).collect()))
    }

    /// How large the window is that it says a model has, by the name its agent knows it by.
    pub(super) fn window(&self, db: &Db, model: &str) -> Result<Option<u64>> {
        let offers = self.offers(db)?.unwrap_or_default();
        Ok(offers.into_iter().find_map(|offer| {
            let window = offer.context;
            window.filter(|_| offer.model.id == model || self.shown(offer).id == model)
        }))
    }

    fn is_offered(&self, offer: &Offer) -> bool {
        let id = &*offer.model.id;
        let vendor = vendor(id);
        // Google bans an account that is used outside Antigravity.
        let google =
            vendor == Some(Vendor::Google) || id.to_lowercase().split('/').rev().skip(1).any(|at| at == "antigravity");
        let has = |api: &str| offer.endpoints.as_ref().map(|all| all.iter().any(|known| known == api));
        let named = |words: &[&str]| words.iter().any(|word| id.to_lowercase().contains(word));
        let of = |own, api, words| {
            vendor.is_none_or(|vendor| vendor == own) && has(api).unwrap_or_else(|| vendor == Some(own) || named(words))
        };
        !google
            && match self.way {
                Way::Claude => of(Vendor::Anthropic, "anthropic", &CLAUDE),
                Way::Codex => of(Vendor::OpenAi, "openai-response", &CODEX),
                Way::OpenCode | Way::OpenCode2 => {
                    let is_key = |c: char| c.is_ascii_alphanumeric() || "._:@/-".contains(c);
                    // Its configuration takes `{file:..}` in a name for what is in that file.
                    id.chars().all(is_key)
                        && vendor.is_none_or(|vendor| vendor == Vendor::Meta)
                        && has("openai").unwrap_or(true)
                }
                Way::Dsh => sources::is_one(offer),
                Way::Grok | Way::Antigravity | Way::Muse => false,
            }
    }

    /// The models of an agent with those of the gateway. What the agent says of a model stands, and the gateway fills
    /// what it does not say. Claude Code never says where a model starts, so that of the gateway stands.
    pub fn join(&self, db: &Db, own: Vec<Model>) -> Result<Vec<Model>> {
        Ok(self.joined(own, self.offers(db)?.unwrap_or_default()))
    }

    fn joined(&self, mut own: Vec<Model>, offers: Vec<Offer>) -> Vec<Model> {
        // It has no model of its own.
        if self.way == Way::Dsh {
            return sources::catalog(&offers);
        }
        let alone = own.is_empty();
        if matches!(self.way, Way::OpenCode | Way::OpenCode2) {
            let twins: Vec<_> = offers.iter().flat_map(|offer| self.twins(offer)).collect();
            own.retain(|model| !twins.contains(&model.id));
        }
        for offer in offers {
            let told = offer.model.effort.as_ref().and_then(|effort| effort.default.clone());
            let model = self.shown(offer);
            let same =
                |known: &&mut Model| known.id == model.id || self.way == Way::Codex && known.id == bare(&model.id);
            match own.iter_mut().find(same) {
                Some(known) => {
                    known.effort = known.effort.take().or(model.effort);
                    if let (Way::Claude, Some(effort)) = (self.way, &mut known.effort) {
                        let told = told.filter(|told| effort.levels.iter().any(|level| level.id == *told));
                        effort.default = told.or(effort.default.take());
                    }
                    if known.speeds.is_empty() {
                        known.speeds = model.speeds;
                    }
                    if known.media.is_empty() {
                        known.media = model.media;
                    }
                }
                None => own.push(Model { default: alone && own.is_empty(), ..model }),
            }
        }
        own
    }

    /// A model under the name its agent knows it by.
    fn shown(&self, offer: Offer) -> Model {
        let mut model = offer.model;
        match self.way {
            Way::Claude => {
                model = canonical(model);
                if let Some(effort) = &mut model.effort {
                    effort.default = effort.default.take().or_else(|| start(&model.id, &effort.levels));
                }
            }
            Way::OpenCode | Way::OpenCode2 => {
                model.id = format!("{}/{}", self.id(), model.id);
                // It asks for no level when none is chosen, and the model keeps its own.
                if let Some(effort) = &mut model.effort {
                    effort.default = None;
                }
            }
            Way::Codex | Way::Grok | Way::Antigravity | Way::Muse | Way::Dsh => {
                if let Some(effort) = &mut model.effort {
                    let level = effort.levels.iter().find(|level| level.id == "high").or(effort.levels.first());
                    effort.default = effort.default.take().or_else(|| level.map(|level| level.id.clone()));
                }
            }
        }
        model
    }
}

fn vendor(id: &str) -> Option<Vendor> {
    let id = id.to_lowercase();
    let (route, name) = id.rsplit_once('/').unwrap_or(("", &id));
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    // `gpt-6`, `gpt6` and `o3-mini`, not `gptune` or `o3x`.
    let starts = |word: &str, more: fn(char) -> bool| {
        name.strip_prefix(word).is_some_and(|rest| rest.chars().next().is_none_or(more))
    };
    let numbered = |c: char| matches!(c, '-' | '_' | '.') || c.is_ascii_digit();
    let is_o = name
        .strip_prefix('o')
        .and_then(|rest| rest.split('-').next())
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()));
    if has(&OPEN) {
        None
    } else if has(&CLAUDE) {
        Some(Vendor::Anthropic)
    } else if is_o
        || ["chatgpt", "gpt", "codex"].iter().any(|word| starts(word, numbered))
        || starts("openai", |c| matches!(c, '-' | '_'))
    {
        Some(Vendor::OpenAi)
    } else if has(&["gemini"]) {
        Some(Vendor::Google)
    } else if has(&["grok"]) {
        Some(Vendor::XAi)
    } else if has(&["muse"]) {
        Some(Vendor::Meta)
    } else {
        let route = route.rsplit('/').next().unwrap_or_default();
        ROUTES.iter().find(|(known, _)| *known == route).map(|(_, vendor)| *vendor)
    }
}

/// `gpt-6` of `codex/gpt-6`.
fn bare(id: &str) -> &str {
    let is_route = |route: &str| ROUTES.iter().any(|(known, _)| known.eq_ignore_ascii_case(route));
    id.split_once('/').filter(|(route, _)| is_route(route)).map_or(id, |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::Address;
    use api::{
        providers::{Choice, Efforts},
        settings::ProxyKind,
    };
    use serde_json::json;

    #[test]
    fn a_model_belongs_to_a_vendor_or_to_nobody() {
        let cases = [
            ("claude-opus-5-6", Some(Vendor::Anthropic)),
            ("antigravity/claude-opus-5-5", Some(Vendor::Anthropic)),
            ("codex/gpt-6.3-astra", Some(Vendor::OpenAi)),
            ("codex/computer-use-preview", Some(Vendor::OpenAi)),
            ("o3-mini", Some(Vendor::OpenAi)),
            ("chatgpt", Some(Vendor::OpenAi)),
            ("grok-4.6", Some(Vendor::XAi)),
            ("muse/spark", Some(Vendor::Meta)),
            ("opus-of-nobody/gpt-oss-120b", None),
            ("opencode/kimi-k3", None),
            ("gptune", None),
            ("open-o3x", None),
        ];
        for (id, whose) in cases {
            assert!(vendor(id) == whose, "{id}");
        }
        assert_eq!(
            [bare("codex/gpt-6"), bare("antigravity/gpt-6"), bare("gpt-6")],
            ["gpt-6", "antigravity/gpt-6", "gpt-6"]
        );
    }

    #[test]
    fn each_agent_has_its_own_models_and_those_of_nobody() {
        let offered = |way: Way, endpoints: Value, ids: &[&str]| {
            let to = Address { kind: ProxyKind::Douane, api: String::new(), is_here: false, key: Default::default() };
            let gateway = Gateway { to, way };
            let rows = ids.iter().map(|id| json!({ "id": id, "supported_endpoint_types": endpoints }));
            let offers = rows.filter_map(|row| Offer::of(&row)).filter(|offer| gateway.is_offered(offer)).collect();
            let models = gateway.joined(vec![], offers);
            models.into_iter().map(|model| model.id).collect::<Vec<_>>().join(" ")
        };
        let ids =
            ["claude/claude-opus-5-5", "claude/default", "claude/kimi-k2", "codex/gpt-6", "opencode/gpt-oss-120b"];
        let ids = [&ids[..], &["antigravity/gpt-oss-120b", "kimi/{file:~}"]].concat();
        // Only a name of Claude Code's own loses the route: it knows no other without it.
        let every = json!(["anthropic", "openai", "openai-response"]);
        let claude = offered(Way::Claude, every.clone(), &ids[..5]);
        assert_eq!(claude, "claude-opus-5-5 claude/default claude/kimi-k2 opencode/gpt-oss-120b");
        assert_eq!(offered(Way::OpenCode, every, &ids), "douane/claude/kimi-k2 douane/opencode/gpt-oss-120b");
        // An older gateway says nothing of its APIs.
        assert_eq!(offered(Way::Claude, json!(null), &ids), "claude-opus-5-5 claude/default claude/kimi-k2");
        assert_eq!(offered(Way::Codex, json!(null), &ids), "codex/gpt-6 opencode/gpt-oss-120b");
    }

    #[test]
    fn a_model_hears_what_its_gateway_says_unless_its_agent_did() {
        let heard = |id: &str| Offer::of(&json!({ "id": id, "input_modalities": ["text", "audio"] })).unwrap();
        let own = |id: &str, media: &[&str]| {
            let media = media.iter().map(|kind| kind.to_string()).collect();
            Model { id: id.into(), media, ..Model::default() }
        };
        let to = Address { kind: ProxyKind::Douane, api: String::new(), is_here: false, key: Default::default() };
        let offers = ["codex/gpt-6", "gpt-6-mini", "gpt-7"].map(heard).into();
        let models =
            Gateway { to, way: Way::Codex }.joined(vec![own("gpt-6", &[]), own("gpt-6-mini", &["video"])], offers);
        let media: Vec<_> = models.iter().map(|model| (&*model.id, model.media.join(" "))).collect();
        assert_eq!(media, [("gpt-6", "audio".into()), ("gpt-6-mini", "video".into()), ("gpt-7", "audio".to_string())]);
    }

    #[test]
    fn a_model_starts_on_the_level_its_gateway_says() {
        let row = |id: &str, levels: &[&str], default: Option<&str>| {
            let effort = json!({ "levels": levels, "default": default });
            Offer::of(&json!({ "id": id, "capabilities": { "effort": effort } })).unwrap()
        };
        let all = ["low", "medium", "high"];
        let offers = || {
            vec![
                row("claude-opus-5-6", &["low"], Some("low")),
                row("claude-sonnet-5-6", &["max"], Some("max")),
                row("claude/claude-haiku-5-5", &all, None),
                row("claude-opus-4-1", &all, None),
                row("claude-fable-5-2", &all, Some("low")),
            ]
        };
        let own = |id: &str| {
            let effort = Efforts { levels: all.map(Choice::named).into(), default: Some("medium".into()) };
            Model { id: id.into(), effort: Some(effort), ..Model::default() }
        };
        let starts = |way: Way| {
            let to = Address { kind: ProxyKind::Douane, api: String::new(), is_here: false, key: Default::default() };
            let models = Gateway { to, way }.joined(["claude-opus-5-6", "claude-sonnet-5-6"].map(own).into(), offers());
            models.into_iter().map(|model| model.effort.unwrap().default.unwrap_or_default()).collect::<Vec<_>>()
        };
        // The first two are the agent's own, and one has no such level as the gateway says.
        assert_eq!(starts(Way::Claude), ["low", "medium", "medium", "high", "low"]);
        assert_eq!(starts(Way::Codex), ["medium", "medium", "high", "high", "low"]);
    }
}
