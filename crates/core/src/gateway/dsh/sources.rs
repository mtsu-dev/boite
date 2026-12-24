//! Who serves the models of DeepSeek through the gateway. DeepSeek Harness offers them by name, after one that stands
//! for whichever plan still has room.
//!
//! The first part of an id says whose plan or account it is, and the last one which model.

use crate::gateway::offer::Offer;
use agents::dsh::EFFORTS;
use api::providers::{Choice, Efforts, Model};

/// It is no route of the gateway: each request goes to a plan that still has room.
pub const AUTO: &str = "auto/deepseek-flash";
/// Whose plans that goes to, in this order. None is paid by the token, which only the person decides to spend. Mistral
/// comes last, as it serves an older model.
const PLANS: [&str; 4] = ["opendesign", "nexus", "opencode_go", "mistral"];
/// What it takes from each of them, the first that it has.
const LINES: [&str; 2] = ["flash-ultrafast", "flash"];
/// The oldest version that the agent works with.
const OLDEST: u32 = 4;

/// Whose plan pays for a model.
pub fn plan(route: &str) -> String {
    route.split('/').next().unwrap_or_default().to_lowercase()
}

/// The plans that a conversation on a model can use.
pub fn plans(model: &str) -> Vec<String> {
    match model {
        // Nobody chose one.
        "" | "default" | AUTO => PLANS.map(String::from).into(),
        model => vec![plan(model)],
    }
}

/// How a person knows who serves a model.
pub fn name(route: &str) -> String {
    let word = |word: &str| match word.split_at_checked(1) {
        Some((first, rest)) => first.to_uppercase() + rest,
        None => word.into(),
    };
    let own = route.split('/').next().unwrap_or_default();
    match &*own.to_lowercase() {
        "auto" => "Auto".into(),
        "opencode_go" => "OpenCode Go".into(),
        "opendesign" => "OpenDesign".into(),
        "openrouter" => "OpenRouter".into(),
        "nexus" => "Fireworks Nexus".into(),
        "mistral" => "Mistral".into(),
        "refuseless" => "Refuseless".into(),
        "deepseek" => "DeepSeek".into(),
        _ => own.split(['-', '_']).filter(|part| !part.is_empty()).map(word).collect::<Vec<_>>().join(" "),
    }
}

/// Whether a model is one of DeepSeek, of any age: a conversation keeps one that nobody lists any more.
pub fn is_deepseek(model: &str) -> bool {
    model.rsplit('/').next().is_some_and(|name| name.to_lowercase().starts_with("deepseek-"))
}

/// Whether a gateway offers it to the agent.
pub fn is_one(offer: &Offer) -> bool {
    Served::of(offer).is_some()
}

/// The list of the agent. The first of it is the one to start with, even where no plan can serve it and it only says
/// so: what is paid by the token is never chosen for the person.
pub fn catalog(offers: &[Offer]) -> Vec<Model> {
    let served = newest(offers);
    if served.is_empty() {
        return vec![];
    }
    let auto = shown(AUTO, "DeepSeek Flash", None);
    let served = served.iter().map(|one| shown(&one.offer.model.id, &one.label(), one.offer.model.effort.as_ref()));
    [Model { default: true, ..auto }].into_iter().chain(served).collect()
}

/// The routes that the first of the list can take, in the order it tries them: one for each plan.
pub fn routes(offers: &[Offer]) -> Vec<String> {
    let served = newest(offers);
    let of = |plan: &str| {
        let has = |line: &str| served.iter().find(|one| one.plan == plan && one.line == line);
        LINES.into_iter().find_map(has).map(|one| one.offer.model.id.clone())
    };
    PLANS.into_iter().filter_map(of).collect()
}

fn shown(id: &str, label: &str, told: Option<&Efforts>) -> Model {
    // All of them can do without thinking, which not each of them says.
    let takes =
        |level: &&str| *level == "off" || told.is_none_or(|told| told.levels.iter().any(|known| known.id == *level));
    let levels: Vec<_> = EFFORTS.into_iter().filter(takes).map(Choice::named).collect();
    let default = levels.last().map(|most| most.id.clone());
    let effort = Some(Efforts { levels, default });
    Model { id: id.into(), name: format!("{label} · {}", name(id)), effort, ..Model::default() }
}

/// A model of DeepSeek, as one source serves it.
struct Served<'a> {
    offer: &'a Offer,
    plan: String,
    /// What is left of its name without its version and its date: `flash`, `flash-fast`, `pro`.
    line: String,
    /// Its version, then the date of its training if it has one, which is newer than none.
    version: [u32; 3],
}

impl<'a> Served<'a> {
    fn of(offer: &'a Offer) -> Option<Self> {
        let id = &offer.model.id;
        // `~deepseek/deepseek-flash-latest` is another name of one that is listed too.
        let (plan, name) = (plan(id), id.rsplit_once('/').filter(|_| !id.contains("/~"))?.1);
        let (big, small, words) = parts(name)?;
        let big = big.parse().ok().filter(|big| *big >= OLDEST && !plan.is_empty())?;
        let words = words.to_lowercase();
        let words: Vec<_> = words.split('-').filter(|word| !word.is_empty()).collect();
        let date = words.iter().find(|word| word.len() == 4 && word.bytes().all(|byte| byte.is_ascii_digit()));
        let line = words.iter().filter(|word| Some(*word) != date).copied().collect::<Vec<_>>().join("-");
        let number = |text: Option<&str>| text.and_then(|text| text.parse().ok()).unwrap_or_default();
        Some(Self { offer, plan, line, version: [big, number(small), number(date.copied())] })
    }

    /// The name of the model, where the gateway has one. OpenRouter says first who made it.
    fn label(&self) -> String {
        let Model { id, name, .. } = &self.offer.model;
        let told = name.split_once(':').map(|(_, rest)| rest).filter(|rest| rest.starts_with(char::is_whitespace));
        let told = told.map_or(&**name, str::trim_start);
        if told.contains(char::is_whitespace) {
            return told.into();
        }
        let (big, small, words) = parts(id.rsplit('/').next().unwrap_or_default()).unwrap_or_default();
        let small = small.map(|small| format!(".{small}")).unwrap_or_default();
        let words = words.split('-').filter_map(|word| word.split_at_checked(1));
        let words = words.map(|(first, rest)| format!(" {}{rest}", first.to_uppercase()));
        format!("DeepSeek V{big}{small}{}", words.collect::<String>())
    }
}

/// The numbers of the version in the name of a model, and what follows them. `v4.1`, `v4-1` and `v4p1` are one version,
/// and `v4-1214` has a date. `None` for any other name, as that of a copy that ends in `:tee`.
fn parts(name: &str) -> Option<(&str, Option<&str>, &str)> {
    let (start, rest) = name.split_at_checked("deepseek-v".len())?;
    let number = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let is_word = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let are_words =
        |text: &str| text.is_empty() || text.strip_prefix('-').is_some_and(|words| words.split('-').all(is_word));
    let (big, rest) = rest.split_at(number(rest));
    let small = rest.strip_prefix(['.', '-', 'p', 'P']).map(|rest| rest.split_at(number(rest)));
    let small = small.filter(|(small, words)| matches!(small.len(), 1 | 2) && are_words(words));
    let (small, words) = small.map_or((None, rest), |(small, words)| (Some(small), words));
    let is_it = start.eq_ignore_ascii_case("deepseek-v") && !big.is_empty() && are_words(words);
    is_it.then_some((big, small, words))
}

/// The newest of each line that a source serves: the plans in their order, then the others.
fn newest(offers: &[Offer]) -> Vec<Served<'_>> {
    let mut newest = Vec::<Served>::new();
    for one in offers.iter().filter_map(Served::of) {
        match newest.iter_mut().find(|known| (&known.plan, &known.line) == (&one.plan, &one.line)) {
            Some(known) if one.version > known.version => *known = one,
            Some(_) => {}
            None => newest.push(one),
        }
    }
    let rank = |plan: &str| PLANS.iter().position(|known| *known == plan).unwrap_or(PLANS.len());
    newest.sort_by(|one, other| (rank(&one.plan), &one.plan).cmp(&(rank(&other.plan), &other.plan)));
    newest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn offers(rows: &[Value]) -> Vec<Offer> {
        rows.iter().filter_map(Offer::of).collect()
    }

    fn row(id: &str, name: &str) -> Value {
        json!({ "id": id, "name": name })
    }

    /// What OpenRouter has, which is paid by the token.
    fn router() -> Vec<Value> {
        let levels = json!(["max", "high", "low", "none"]);
        vec![
            row("openrouter/deepseek/deepseek-v3.2", "DeepSeek: DeepSeek V3.2"),
            json!({ "id": "openrouter/deepseek/deepseek-v4-pro-0813", "name": "DeepSeek: DeepSeek V4 Pro 0813",
                "reasoning_efforts": levels }),
            row("openrouter/deepseek/deepseek-v4-flash-0731", "DeepSeek: DeepSeek V4 Flash 0731"),
            row("openrouter/deepseek/deepseek-v4.1-flash-1214", "DeepSeek: DeepSeek V4.1 Flash 1214"),
            row("openrouter/deepseek/deepseek-v4.1-flash", "DeepSeek: DeepSeek V4.1 Flash"),
            json!({ "id": "openrouter/deepseek/deepseek-v4.1-flash-1214:tee" }),
            json!({ "id": "openrouter/~deepseek/deepseek-flash-latest" }),
            json!({ "id": "openrouter/~deepseek/deepseek-v4.1-flash" }),
        ]
    }

    #[test]
    fn each_source_has_its_newest_models_under_its_name() {
        let rows = [
            router(),
            vec![
                row("mistral/deepseek-v4-1-flash-1017", "DeepSeek V4.1 Flash 1017"),
                json!({ "id": "opencode_go/deepseek-v4-pro", "name": "DeepSeek V4 Pro", "reasoning_efforts": ["max", "high"] }),
                row("opencode_go/deepseek-v4.1-flash", "DeepSeek V4.1 Flash 1214"),
                row("nexus/accounts/fireworks/models/deepseek-v4p1-flash-1214", "DeepSeek V4.1 Flash 1214"),
                row(
                    "nexus/accounts/fireworks/routers/deepseek-v4p1-flash-1214-ultrafast",
                    "DeepSeek V4.1 Flash 1214 Ultra-fast",
                ),
                json!({ "id": "opendesign/deepseek-v4.1-flash-eco" }),
                json!({ "id": "opendesign/kimi-k3" }),
                json!({ "id": "deepseek-v4.1-flash" }),
            ],
        ];
        let offers = offers(&rows.concat());
        let models = catalog(&offers);
        let names: Vec<_> = models.iter().map(|model| &*model.name).collect();
        assert_eq!(
            names,
            [
                "DeepSeek Flash · Auto",
                "DeepSeek V4.1 Flash Eco · OpenDesign",
                "DeepSeek V4.1 Flash 1214 · Fireworks Nexus",
                "DeepSeek V4.1 Flash 1214 Ultra-fast · Fireworks Nexus",
                "DeepSeek V4 Pro · OpenCode Go",
                "DeepSeek V4.1 Flash 1214 · OpenCode Go",
                "DeepSeek V4.1 Flash 1017 · Mistral",
                "DeepSeek V4 Pro 0813 · OpenRouter",
                "DeepSeek V4.1 Flash 1214 · OpenRouter",
            ]
        );
        let levels = |at: usize| {
            let effort = models[at].effort.as_ref().unwrap();
            let levels: Vec<_> = effort.levels.iter().map(|level| &*level.id).collect();
            (levels.join(" "), effort.default.clone().unwrap())
        };
        assert_eq!([levels(4), levels(1)], ["off high max", "off low high max"].map(|all| (all.into(), "max".into())));
        // Nothing paid by the token, and no model that is not the one it stands for.
        assert_eq!(
            routes(&offers),
            [
                "nexus/accounts/fireworks/routers/deepseek-v4p1-flash-1214-ultrafast",
                "opencode_go/deepseek-v4.1-flash",
                "mistral/deepseek-v4-1-flash-1017",
            ]
        );
    }

    #[test]
    fn the_list_starts_with_the_plans_even_where_there_is_none() {
        let offers_of_router = offers(&router());
        let listed: Vec<_> = catalog(&offers_of_router).into_iter().map(|model| (model.id, model.default)).collect();
        let expected = [
            (AUTO, true),
            ("openrouter/deepseek/deepseek-v4-pro-0813", false),
            ("openrouter/deepseek/deepseek-v4.1-flash-1214", false),
        ];
        assert_eq!(listed, expected.map(|(id, default)| (id.to_string(), default)));
        assert!(routes(&offers_of_router).is_empty());
        assert!(catalog(&offers(&router()[..1])).is_empty(), "nothing of the version it needs");
    }

    #[test]
    fn a_model_is_named_after_its_id_and_its_source() {
        let named = |id: &str| catalog(&offers(&[json!({ "id": id })]))[1].name.clone();
        for (id, name) in [
            ("constructor/deepseek-v4.1-flash", "DeepSeek V4.1 Flash · Constructor"),
            ("my-own_source/x/DeepSeek-V4p1-Flash", "DeepSeek V4.1 Flash · My Own Source"),
            ("mistral/deepseek-v4-1-flash-1017", "DeepSeek V4.1 Flash 1017 · Mistral"),
            ("refuseless/deepseek-v5", "DeepSeek V5 · Refuseless"),
            ("nexus/deepseek-v4-1214-flash", "DeepSeek V4 1214 Flash · Fireworks Nexus"),
        ] {
            assert_eq!(named(id), name);
        }
    }

    #[test]
    fn the_newest_is_that_of_the_last_version_then_of_the_last_date() {
        let newest = |ids: [&str; 3]| {
            let offers = offers(&ids.map(|id| json!({ "id": format!("a/deepseek-{id}") })));
            let ids: Vec<_> = newest(&offers).iter().map(|one| one.offer.model.id.replace("a/deepseek-", "")).collect();
            ids.join(" ")
        };
        assert_eq!(newest(["v4.1-flash-1017", "v4-flash-1214", "v4.1-flash"]), "v4.1-flash-1017");
        assert_eq!(newest(["v4-9-pro", "v4p10-pro", "v5-flash"]), "v4p10-pro v5-flash");
        assert_eq!(newest(["v4.1-flash", "v4-1-flash", "v3.9-flash"]), "v4.1-flash", "the first of two that are one");
    }
}
