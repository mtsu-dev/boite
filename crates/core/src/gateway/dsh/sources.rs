//! Who serves the models of DeepSeek through the gateway. DeepSeek Harness offers them by name, after the Auto of Douane
//! where it has one, which stands for whichever plan still has room.
//!
//! The first part of an id says whose plan or account it is, and the last one which model.

use crate::{gateway::offer::Offer, order};
use agents::dsh::{EFFORTS, ROUTE};
use api::providers::{Choice, Efforts, Model};
use std::cmp::Ordering;

/// A model of Douane itself, which gives each request to a plan that still has room. Others of it keep to one version,
/// as `auto/deepseek-v4.1-flash-1214`.
pub const AUTO: &str = "auto/deepseek-flash";
/// Whose plans that goes to, for what is left of them and for the order of the list. None is paid by the token, which
/// only the person decides to spend.
const PLANS: [&str; 4] = ["opendesign", "nexus", "opencode_go", "mistral"];
/// The oldest version that the agent works with.
const OLDEST: u32 = 4;

/// Whose plan pays for a model.
pub fn plan(route: &str) -> String {
    route.split('/').next().unwrap_or_default().to_lowercase()
}

/// Whether Douane itself picks who answers for a model.
pub fn is_auto(model: &str) -> bool {
    plan(model) == "auto" && is_deepseek(model)
}

/// The plans that a conversation on a model can use, where the list of an account may say those of an Auto.
pub fn plans(model: &str, listed: &[Model]) -> Vec<String> {
    if !is_auto(model) {
        return vec![plan(model)];
    }
    let told = listed.iter().find(|one| one.id == model).map(|one| one.sources.clone());
    told.filter(|told| !told.is_empty()).unwrap_or_else(|| PLANS.map(String::from).into())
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
    offer.model.id == AUTO || Served::of(offer).is_some()
}

/// The list of the agent. It starts with each Auto that the gateway has, that of any version first, and else with a Flash
/// of the first plan that serves one. Where only the token pays, nothing is picked for the person.
pub fn catalog(offers: &[Offer]) -> Vec<Model> {
    let served = newest(offers);
    let auto = offers.iter().find(|offer| offer.model.id == AUTO).map(|offer| {
        let sources = offer.model.sources.clone();
        Model { default: true, sources, ..shown(AUTO, "DeepSeek Flash", None) }
    });
    let first = flash(&served).filter(|_| auto.is_none());
    let served = served.iter().map(|one| {
        let Model { id, effort, sources, .. } = &one.offer.model;
        let sources = if is_auto(id) { sources.clone() } else { Vec::new() };
        Model { default: first == Some(&**id), sources, ..shown(id, &one.label(), effort.as_ref()) }
    });
    auto.into_iter().chain(served).collect()
}

/// The newest Auto that is a Flash, or the plain one of the first plan that has any, or what it has of it.
fn flash<'a>(served: &[Served<'a>]) -> Option<&'a str> {
    let mut all = served.iter().filter(|one| is_free(&one.plan) && one.line.starts_with("flash"));
    let first = all.clone().next()?;
    let plain = all.find(|one| one.plan == first.plan && one.line == "flash");
    Some(&plain.unwrap_or(first).offer.model.id)
}

/// Whether nothing of it is paid by the token.
fn is_free(plan: &str) -> bool {
    plan == "auto" || PLANS.contains(&plan)
}

/// The one that does small things for the core: Auto, or else a Flash that a plan pays for.
pub fn small(listed: &[Model]) -> String {
    let is_flash = |id: &str| {
        let words = id.rsplit('/').next().and_then(parts).map(|(_, _, words)| words.to_lowercase());
        is_free(&plan(id)) && words.is_some_and(|words| words.contains("-flash"))
    };
    let first = listed.iter().filter(|model| model.default);
    let mut ids = first.chain(listed).map(|model| &*model.id);
    ids.find(|id| *id == AUTO || is_flash(id)).unwrap_or(ROUTE).into()
}

fn shown(id: &str, label: &str, told: Option<&Efforts>) -> Model {
    let has = |told: &Efforts, level: &str| told.levels.iter().any(|known| known.id == level);
    let thinks = |told: &Efforts| told.levels.iter().any(|level| !matches!(&*level.id, "off" | "none"));
    // Where the agent knows none of the ways to think, the row says as little as one without any.
    let told = told.filter(|told| !thinks(told) || EFFORTS[1..].iter().any(|level| has(told, level)));
    // All of them can do without thinking, which not each of them says.
    let takes = |level: &&str| *level == "off" || told.is_none_or(|told| has(told, level));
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

/// The newest of each line that a source serves: each Auto, the plans in their order, then the others. An Auto is there
/// to choose its version, so every one stays.
fn newest(offers: &[Offer]) -> Vec<Served<'_>> {
    let mut newest = Vec::<Served>::new();
    for one in offers.iter().filter_map(Served::of) {
        let is_same = |known: &Served| (&known.plan, &known.line) == (&one.plan, &one.line) && one.plan != "auto";
        match newest.iter_mut().find(|known| is_same(known)) {
            Some(known) if one.version > known.version => *known = one,
            Some(_) => {}
            None => newest.push(one),
        }
    }
    let rank = |plan: &str| match PLANS.iter().position(|known| *known == plan) {
        Some(at) => at + 1,
        None if plan == "auto" => 0,
        None => PLANS.len() + 1,
    };
    order::by(&mut newest, |one, other| {
        let by_plan = (rank(&one.plan), &one.plan).cmp(&(rank(&other.plan), &other.plan));
        by_plan.then_with(|| if one.plan == "auto" { other.version.cmp(&one.version) } else { Ordering::Equal })
    });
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
                row("auto/deepseek-v4.1-flash-1017", "DeepSeek V4.1 Flash 1017"),
                json!({ "id": AUTO, "name": "DeepSeek Flash", "sources": ["opendesign/a", "nexus/a/b", "nexus/a/c"] }),
                json!({ "id": "auto/deepseek-v4.1-flash-1214", "name": "DeepSeek V4.1 Flash 1214", "sources": ["Mistral/a"] }),
            ],
        ];
        let offers = offers(&rows.concat());
        let models = catalog(&offers);
        let names: Vec<_> = models.iter().map(|model| &*model.name).collect();
        assert_eq!(
            names,
            [
                "DeepSeek Flash · Auto",
                "DeepSeek V4.1 Flash 1214 · Auto",
                "DeepSeek V4.1 Flash 1017 · Auto",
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
        assert_eq!([levels(6), levels(3)], ["off high max", "off low high max"].map(|all| (all.into(), "max".into())));
        assert_eq!(models.iter().map(|model| model.default).collect::<Vec<_>>()[..2], [true, false]);
        assert_eq!(small(&models), AUTO);
        assert_eq!(plans(AUTO, &models), ["opendesign", "nexus"]);
        assert_eq!(plans(&models[1].id, &models), ["mistral"]);
        assert_eq!(plans(&models[2].id, &models), PLANS, "the gateway did not say");
        assert_eq!(plans(&models[3].id, &models), ["opendesign"]);
    }

    #[test]
    fn a_model_thinks_whatever_its_source_calls_the_levels() {
        let levels = |told: &[&str]| {
            let row = json!({ "id": "a/deepseek-v4.1-flash", "reasoning_efforts": told });
            let effort = catalog(&offers(&[row]))[0].effort.clone().unwrap();
            let levels: Vec<_> = effort.levels.iter().map(|level| &*level.id).collect();
            (levels.join(" "), effort.default.unwrap())
        };
        assert_eq!(levels(&["medium", "high"]), ("off high".into(), "high".into()));
        assert_eq!(levels(&["none"]), ("off".into(), "off".into()), "it cannot");
        for unknown in [&["medium"][..], &["none", "medium"], &[]] {
            assert_eq!(levels(unknown), ("off low high max".into(), "max".into()), "{unknown:?}");
        }
    }

    #[test]
    fn without_auto_the_list_starts_on_a_flash_of_a_plan_and_nothing_costs_by_the_token() {
        let start = |rows: &[Value]| {
            let models = catalog(&offers(rows));
            let first: Vec<_> = models.iter().filter(|model| model.default).map(|model| model.id.clone()).collect();
            (first.join(" "), small(&models))
        };
        let ids = |ids: &[&str]| ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>();
        let is = |first: &str, small: &str| (first.to_string(), small.to_string());
        let (fast, plain) = ("nexus/x/deepseek-v4p1-flash-1214-ultrafast", "nexus/x/deepseek-v4p1-flash-1214");
        let pro = "opendesign/deepseek-v4.1-pro";
        assert_eq!(start(&ids(&[ROUTE, pro, fast, plain])), is(plain, plain));
        assert_eq!(start(&ids(&[ROUTE, pro, fast])), is(fast, fast));
        assert_eq!(start(&ids(&[pro])), is("", ROUTE));
        assert_eq!(start(&ids(&[AUTO])), is(AUTO, AUTO));
        let (old, new) = ("auto/deepseek-v4.1-flash-1214", "auto/deepseek-v4.1-flash-1228");
        assert_eq!(start(&ids(&[plain, old, new])), is(new, new));
        assert_eq!(start(&router()), is("", ROUTE));
        assert!(catalog(&offers(&router()[..1])).is_empty(), "nothing of the version it needs");
    }

    #[test]
    fn a_model_is_named_after_its_id_and_its_source() {
        let named = |id: &str| catalog(&offers(&[json!({ "id": id })]))[0].name.clone();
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
