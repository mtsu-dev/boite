//! The models of a gateway: what it lists, which of them an agent is offered, and how they join those the agent has.

use super::{Gateway, Way, offer::Offer};
use crate::{
    App,
    error::{Error, Result},
    store::Db,
};
use agents::claude::start;
use api::providers::Model;
use serde::{Deserialize, Serialize};

const DOCUMENT: &str = "gateway.models";

/// Its last list, and whose it is.
#[derive(Default, Serialize, Deserialize)]
struct Listed {
    route: String,
    offers: Vec<Offer>,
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

/// Those that anybody may serve, whatever else is in their name.
const OPEN: [&str; 8] = ["gpt-oss", "kimi", "qwen", "llama", "deepseek", "mistral", "mixtral", "glm"];

impl Gateway {
    /// Whether Boite reads its list. The others have it from the gateway themselves.
    pub fn lists(&self) -> bool {
        !matches!(self.way, Way::Grok | Way::Antigravity | Way::Dsh)
    }

    /// Asks it for its models, and keeps them.
    pub async fn list(&self, app: &'static App) -> Result<()> {
        let said = self.get("models", "model discovery").await?.unwrap_or_default();
        let Some(rows) = said["data"].as_array() else {
            return Err(Error::Unavailable(format!("{} lists no models at its address.", self.name())));
        };
        let mut offers = Vec::<Offer>::new();
        for offer in rows.iter().filter_map(Offer::of) {
            if offers.iter().all(|known| known.model.id != offer.model.id) {
                offers.push(offer);
            }
        }
        app.write(|tx| tx.put_document(DOCUMENT, &Listed { route: self.route(), offers }))
    }

    /// What this one offers its agent, unless it was never asked.
    pub(super) fn offers(&self, db: &Db) -> Result<Option<Vec<Offer>>> {
        let listed: Listed = db.document(DOCUMENT)?;
        if listed.route != self.route() {
            return Ok(None);
        }
        Ok(Some(listed.offers.into_iter().filter(|offer| self.is_offered(offer)).collect()))
    }

    fn is_offered(&self, offer: &Offer) -> bool {
        let id = &*offer.model.id;
        let vendor = vendor(id);
        // Google bans an account that is used outside Antigravity.
        let google =
            vendor == Some(Vendor::Google) || id.to_lowercase().split('/').rev().skip(1).any(|at| at == "antigravity");
        let has = |api: &str| offer.endpoints.as_ref().map(|all| all.iter().any(|known| known == api));
        let of = |own, api| vendor.is_none_or(|vendor| vendor == own) && has(api).unwrap_or(vendor == Some(own));
        !google
            && match self.way {
                Way::Claude => of(Vendor::Anthropic, "anthropic"),
                Way::Codex => of(Vendor::OpenAi, "openai-response"),
                Way::OpenCode | Way::OpenCode2 => {
                    vendor.is_none_or(|vendor| vendor == Vendor::Meta) && has("openai").unwrap_or(true)
                }
                Way::Grok | Way::Antigravity | Way::Dsh => false,
            }
    }

    /// The models of an agent with those of the gateway. What the agent says of a model stands, and the gateway fills
    /// what it does not say. Claude Code never says where a model starts, so that of the gateway stands.
    pub fn join(&self, db: &Db, own: Vec<Model>) -> Result<Vec<Model>> {
        Ok(self.joined(own, self.offers(db)?.unwrap_or_default()))
    }

    fn joined(&self, mut own: Vec<Model>, offers: Vec<Offer>) -> Vec<Model> {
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
                if let Some(id) = model.id.strip_prefix("claude/").filter(|id| !id.contains('/')) {
                    model.id = id.into();
                }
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
            Way::Codex | Way::Grok | Way::Antigravity | Way::Dsh => {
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
    } else if has(&["claude", "opus", "sonnet", "haiku", "fable"]) {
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
