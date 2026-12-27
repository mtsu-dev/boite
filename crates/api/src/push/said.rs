//! What a notification says, whoever shows it: a push service, or the window on the machine of the person.

use super::Kind;
use crate::{accounts::QuotaAlert, permissions::Permission, questions::Question, settings::SettingAsk};

/// What a permission is asked for.
pub fn permission(asked: &Permission) -> String {
    let target = ["command", "file_path", "path", "url", "pattern"]
        .into_iter()
        .find_map(|name| asked.input[name].as_str().filter(|target| !target.trim().is_empty()));
    match (&asked.description, target) {
        (Some(description), _) => description.clone(),
        (None, Some(target)) => format!("{}: {target}", asked.tool_name),
        (None, None) => asked.tool_name.clone(),
    }
}

/// A card that applies a change is an approval, whether its agent waits for it or not.
pub fn question(asked: &Question) -> Kind {
    let changes = matches!(asked.setting, Some(SettingAsk::Change { .. })) || asked.model_switch == Some(true);
    if changes || asked.agent_setting.is_some() || asked.mail_access.is_some() {
        Kind::Approvals
    } else if asked.r#async == Some(true) && asked.decision.is_none() && asked.setting.is_none() {
        Kind::Optional
    } else {
        Kind::Questions
    }
}

/// What a notification of an alert is called: the account without the address of its owner, and what the window is of.
pub fn limit(alert: &QuotaAlert) -> String {
    let is_address = |word: &str| word.split_once('@').is_some_and(|(who, host)| !who.is_empty() && host.contains('.'));
    let parts = alert
        .label
        .split(" · ")
        .map(|part| part.split_whitespace().filter(|word| !is_address(word)).collect::<Vec<_>>().join(" "));
    let label = parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    let provider = &alert.provider_name;
    let name = match label {
        label if label.is_empty() => provider.clone(),
        label if label.contains(provider) => label,
        label => format!("{provider} · {label}"),
    };
    let parts = alert.window.label.split(" · ").filter(|part| {
        let part = part.to_lowercase();
        !["week", "hour", "seven"].iter().any(|word| part.contains(word)) && !part.starts_with(|c: char| c.is_numeric())
    });
    [&*name].into_iter().chain(parts).collect::<Vec<_>>().join(" · ")
}
