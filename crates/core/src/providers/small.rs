//! The model that does small things for the core, and the newest of a family.

use super::{
    Provider,
    models::{kept, known},
};
use crate::{error::Result, gateway::dsh::sources, store::Db};
use agents::Protocol;
use api::{AccountId, providers::Model};

/// The model that does small things for the core: the newest of the smallest family an account has. `None` leaves it to
/// the agent. It is one of the account's own: whatever else a gateway offers beside those may be paid by the token, which
/// only a person decides to spend.
pub fn model(db: &Db, provider: &Provider, protocol: Protocol, account: AccountId) -> Result<Option<String>> {
    let (families, otherwise): (&[&str], _) = match protocol {
        Protocol::Claude => (&["haiku"], "haiku"),
        Protocol::Codex => (&["luna", "mini"], "gpt-6-luna"),
        Protocol::Dsh => return Ok(Some(sources::small(&known(db, provider, account)?))),
        Protocol::Acp if provider.id == "opencode" => (&[], "openai/gpt-6-luna"),
        Protocol::Acp | Protocol::Echo | Protocol::Muse | Protocol::Pi => return Ok(None),
    };
    let listed = kept(db, account)?.map(|kept| kept.models.read()).transpose()?;
    let listed = listed.unwrap_or_else(|| provider.models.clone());
    // It has the models of whatever its person signed in to.
    if protocol == Protocol::Acp && listed.iter().all(|model| model.id != otherwise) {
        return Ok(None);
    }
    Ok(Some(own(&listed, families).unwrap_or(otherwise).into()))
}

/// The newest of the first family that the account itself has.
fn own<'a>(listed: &'a [Model], families: &[&str]) -> Option<&'a str> {
    let of = |family: &&str| newest(listed, |id| !is_routed(id) && id.split('-').any(|word| word == *family));
    families.iter().find_map(of)
}

/// Whether a gateway serves a model from another source than the account: `openrouter/anthropic/claude-haiku-5.5`. Not
/// for an agent whose own models have names like that.
pub fn is_routed(id: &str) -> bool {
    id.contains('/')
}

/// The newest of the models that `is_one` says yes to, but for a variant such as `[1m]`.
pub fn newest<'a>(listed: impl IntoIterator<Item = &'a Model>, is_one: impl Fn(&str) -> bool) -> Option<&'a str> {
    let ids = listed.into_iter().map(|model| &*model.id);
    ids.filter(|id| !id.contains('[') && is_one(id)).max_by_key(|id| version(id))
}

/// The numbers in the name of a model, but for the date of its release.
fn version(id: &str) -> Vec<u32> {
    let numbers = id.split(|letter: char| !letter.is_ascii_digit()).filter(|number| number.len() != 8);
    numbers.filter_map(|number| number.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::{own, version};
    use api::providers::Model;

    #[test]
    fn a_later_model_has_a_larger_number() {
        assert!(version("claude-haiku-5-5") > version("claude-haiku-4-5-20251001"));
        assert!(version("gpt-6-luna") > version("gpt-5.6-luna"));
    }

    #[test]
    fn a_route_of_a_gateway_is_never_taken_by_itself() {
        let (claude, codex): (&[&str], &[&str]) = (&["haiku"], &["luna", "mini"]);
        for (families, listed, expected) in [
            // The same version, newer ones and none of its own.
            (claude, "claude-haiku-5-5 openrouter/anthropic/claude-haiku-5.5", Some("claude-haiku-5-5")),
            (
                claude,
                "claude-haiku-5-5 opencode_go/claude-haiku-5-5 claude-haiku-4-5-20251001",
                Some("claude-haiku-5-5"),
            ),
            (claude, "openrouter/anthropic/claude-haiku-6 claude-haiku-5-5", Some("claude-haiku-5-5")),
            (claude, "claude-opus-5-6 openrouter/anthropic/claude-haiku-5.5", None),
            (codex, "gpt-6-luna openrouter/openai/gpt-6-luna-pro", Some("gpt-6-luna")),
            (codex, "gpt-5-mini openrouter/openai/gpt-6-luna-pro", Some("gpt-5-mini")),
        ] {
            let model = |id: &str| Model { id: id.into(), ..Model::default() };
            let models: Vec<_> = listed.split(' ').map(model).collect();
            assert_eq!(own(&models, families), expected, "{listed}");
        }
    }
}
