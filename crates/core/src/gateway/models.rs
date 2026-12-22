//! The models of a gateway: what it lists, which of them an agent is offered, and how they join those the agent has.

use super::{Gateway, Way};
use crate::{
    App,
    error::{Error, Result},
    store::Db,
};
use agents::claude::start;
use api::providers::{Choice, Efforts, Model};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DOCUMENT: &str = "gateway.models";

/// Its last list, and whose it is.
#[derive(Default, Serialize, Deserialize)]
struct Listed {
    route: String,
    offers: Vec<Offer>,
}

/// A model, as the gateway lists it.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub model: Model,
    /// The APIs that have it, when the gateway says so.
    endpoints: Option<Vec<String>>,
    /// It takes a number of tokens to think with rather than a level.
    pub budget: bool,
    /// It takes no level of effort, which is not the same as nothing said of it.
    pub refuses_effort: bool,
    pub context: Option<u64>,
    pub output: Option<u64>,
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

impl Offer {
    pub(super) fn named(id: &str) -> Self {
        Self { model: Model { id: id.into(), name: id.into(), ..Model::default() }, ..Self::default() }
    }
}

impl Gateway {
    /// Whether Boite reads its list. The others have it from the gateway themselves.
    pub fn lists(&self) -> bool {
        !matches!(self.way, Way::Grok | Way::Antigravity)
    }

    /// Asks it for its models, and keeps them.
    pub async fn list(&self, app: &'static App) -> Result<()> {
        let said = self.get("models", "list its models").await?.unwrap_or_default();
        let Some(rows) = said["data"].as_array() else {
            return Err(Error::Unavailable(format!("{} lists no models at its address.", self.name())));
        };
        let mut offers = Vec::<Offer>::new();
        for offer in rows.iter().filter_map(offer) {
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
                Way::Grok | Way::Antigravity => false,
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
            Way::Codex | Way::Grok | Way::Antigravity => {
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

/// One row of the list.
fn offer(row: &Value) -> Option<Offer> {
    let id = row["id"].as_str().filter(|id| (1..=200).contains(&id.len()))?;
    let (thinking, says) = (&row["thinking"], &row["capabilities"]);
    let marked = choices(&row["reasoning_efforts"]);
    let scale = [&says["effort"]["levels"], &thinking["levels"]].into_iter().find(|scale| scale.is_array());
    let mut levels = scale.map_or_else(|| marked.clone(), choices);
    let refuses_effort =
        says["effort"] == false || (scale.is_some() || row["reasoning_efforts"].is_array()) && levels.is_empty();
    if says["adaptive_thinking"] == true {
        // Claude Code has it as a word in the prompt.
        levels.push((Choice::named("ultrathink"), false));
    }
    let told = says["effort"]["default"].as_str().map(String::from);
    let told = told.or_else(|| marked.iter().find(|(_, is_default)| *is_default).map(|(level, _)| level.id.clone()));
    let levels: Vec<_> = levels.into_iter().map(|(level, _)| level).collect();
    let known = |id: &String| levels.iter().any(|level| level.id == *id);
    let default = told.filter(known);
    let some = |value: &Value| value.as_u64().filter(|tokens| *tokens > 0);
    Some(Offer {
        model: Model {
            id: id.into(),
            name: row["name"]
                .as_str()
                .or(row["display_name"].as_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(id)
                .into(),
            effort: (!levels.is_empty()).then_some(Efforts { levels, default }),
            speeds: speeds(row),
            ..Model::default()
        },
        endpoints: serde_json::from_value(row["supported_endpoint_types"].clone()).ok(),
        budget: some(&thinking["min"]).or(some(&thinking["max"])).is_some() || thinking["dynamic_allowed"] == true,
        refuses_effort,
        context: some(&row["context_length"]).or(some(&row["context_window"])),
        output: some(&row["max_output_tokens"]),
    })
}

/// Levels or tiers, each by its name alone or with more, and whether it is the one to start with.
fn choices(list: &Value) -> Vec<(Choice, bool)> {
    let mut choices = Vec::<(Choice, bool)>::new();
    for entry in list.as_array().into_iter().flatten() {
        let id = ["id", "effort"].iter().find_map(|name| entry[name].as_str()).or(entry.as_str()).unwrap_or_default();
        let is_id =
            !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if is_id && choices.iter().all(|(known, _)| known.id != id) {
            let mut choice = Choice::named(id);
            if let Some(label) = entry["label"].as_str().or(entry["name"].as_str()) {
                choice.label = label.into();
            }
            choice.description = entry["description"].as_str().map(Into::into);
            choices.push((choice, entry["default"] == true));
        }
    }
    choices
}

/// The tiers that are faster than the usual one. `fast` is what older lists call `priority`.
fn speeds(row: &Value) -> Vec<Choice> {
    let mut speeds = Vec::<Choice>::new();
    for list in [&row["capabilities"]["speed"]["options"], &row["service_tiers"]] {
        for (tier, _) in choices(list) {
            if !matches!(&*tier.id, "default" | "standard") && speeds.iter().all(|known| known.id != tier.id) {
                speeds.push(tier);
            }
        }
    }
    if speeds.iter().any(|tier| tier.id == "priority") {
        speeds.retain(|tier| tier.id != "fast");
    }
    speeds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::Address;
    use api::settings::ProxyKind;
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
    fn a_row_says_what_the_model_takes() {
        let ids = |choices: &[Choice]| choices.iter().map(|choice| choice.id.clone()).collect::<Vec<_>>().join(" ");
        // The row, its levels, the one it says it starts on, its speeds, and whether it refuses levels.
        let cases = [
            (json!({ "thinking": { "levels": ["low", "high"] } }), "low high", None, "", false),
            (
                json!({ "capabilities": { "effort": { "levels": ["low", "max"], "default": "max" }, "adaptive_thinking": true } }),
                "low max ultrathink",
                Some("max"),
                "",
                false,
            ),
            (
                json!({ "reasoning_efforts": [{ "id": "high" }, { "id": "low", "default": true }] }),
                "high low",
                Some("low"),
                "",
                false,
            ),
            (json!({ "thinking": { "levels": [] } }), "", None, "", true),
            (json!({ "thinking": null }), "", None, "", false),
            (
                json!({ "service_tiers": ["default", { "id": "priority", "name": "Fast" }],
                "capabilities": { "speed": { "options": [{ "id": "fast" }] } } }),
                "",
                None,
                "priority",
                false,
            ),
        ];
        for (mut row, levels, default, tiers, refuses) in cases {
            row["id"] = json!("a");
            let offer = offer(&row).unwrap();
            let effort = offer.model.effort.unwrap_or(Efforts { levels: vec![], default: None });
            assert_eq!((&*ids(&effort.levels), effort.default.as_deref()), (levels, default), "{row}");
            assert_eq!((&*ids(&offer.model.speeds), offer.refuses_effort), (tiers, refuses), "{row}");
        }
        assert!(offer(&json!({ "name": "no id" })).is_none());
    }

    #[test]
    fn a_model_starts_on_the_level_its_gateway_says() {
        let row = |id: &str, levels: &[&str], default: Option<&str>| {
            let effort = json!({ "levels": levels, "default": default });
            offer(&json!({ "id": id, "capabilities": { "effort": effort } })).unwrap()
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
            let to = Address { kind: ProxyKind::Douane, api: String::new(), key: Default::default() };
            let models = Gateway { to, way }.joined(["claude-opus-5-6", "claude-sonnet-5-6"].map(own).into(), offers());
            models.into_iter().map(|model| model.effort.unwrap().default.unwrap_or_default()).collect::<Vec<_>>()
        };
        // The first two are the agent's own, and one has no such level as the gateway says.
        assert_eq!(starts(Way::Claude), ["low", "medium", "medium", "high", "low"]);
        assert_eq!(starts(Way::Codex), ["medium", "medium", "high", "high", "low"]);
    }
}
