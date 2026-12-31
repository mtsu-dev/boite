//! The person's own command line of Antigravity, which one account runs.

use super::{add, list, of};
use crate::{
    core::{Core, Folder, script},
    providers::alone,
};
use api::{
    accounts::{self, Account, AccountStatus, SignInTerminalParams},
    gateway,
    providers::{self, Listing},
    terminals::Printed,
};
use serde_json::{Value, json};
use std::fs;

/// Speaks as far as a list of its models, and says what it was started with.
const AGY: &str = r#"echo "$* $AGY_CLI_DISABLE_AUTO_UPDATE $GEMINI_HOME" >> "$HOME/started"
[ "$1" = acp ] || { echo "the menu of agy"; read -r choice; exit 0; }
while read -r line; do
    id=${line#*\"id\":}; id=${id%%[,\}]*}
    say() { echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}"; }
    case "$line" in
        *'"initialize"'*) say '{"protocolVersion":1,"agentCapabilities":{},"authMethods":[{"id":"oauth-personal","name":"Google"}]}';;
        *'"session/new"'*) say '{"sessionId":"s","models":{"currentModelId":"g","availableModels":[{"modelId":"g","name":"G"}]}}';;
        *'"authenticate"'*) echo authenticate >> "$HOME/started"; say '{}';;
        *'"id"'*) say '{}';;
    esac
done"#;

async fn shown(core: &Core) -> providers::Provider {
    let listing: Listing = core.call::<providers::List>(api::Empty {}).await;
    let mut all = listing.loaded.iter().map(|one| one.read().unwrap());
    all.find(|provider| provider.id == "antigravity").unwrap()
}

#[tokio::test]
async fn antigravity_runs_the_program_of_the_person_for_one_account() {
    let folder = Folder::new();
    let agy = folder.path().join("home/.local/bin/agy");
    script(&agy, AGY);
    let started = || fs::read_to_string(folder.path().join("home/started")).unwrap_or_default();
    let mut core = alone(&folder).await;
    assert!(!shown(&core).await.available, "nobody asked for it");
    let link = |program: Value| json!({ "providerId": "antigravity", "label": "Work", "antigravityCli": program });
    for (program, why) in [
        (json!("/bin/sh"), "antigravityCli expects agy or the full path to the Antigravity CLI for Antigravity"),
        (json!("/nowhere/agy"), "Boite cannot find /nowhere/agy on this machine"),
    ] {
        let problem = core.refused::<accounts::Add>(link(program)).await;
        assert_eq!((&*problem.message, &problem.data.unwrap()["field"]), (why, &json!("antigravityCli")));
    }
    let own = core.ask::<accounts::Add>(link(json!("agy"))).await;
    assert_eq!((own.status, &own.isolation_dir), (AccountStatus::Ok, &None));
    assert!(shown(&core).await.available, "with no server of Boite's own");
    assert_eq!(
        core.refused::<accounts::Add>(link(json!("agy"))).await.message,
        "The Antigravity CLI account is already connected."
    );

    let probe = |account: &Account| json!({ "providerId": "antigravity", "accountId": account.id, "refresh": true });
    let models = core.ask::<providers::Probe>(probe(&own)).await.models.read().unwrap();
    assert_eq!(models.iter().map(|model| &*model.id).collect::<Vec<_>>(), ["default", "g"]);
    assert_eq!(started(), "acp true \n", "it signs in by itself, and has its own settings");
    let size = SignInTerminalParams { account_id: own.id, cols: 80, rows: 24 };
    let shell = core.call::<accounts::SignInTerminal>(size).await;
    if !shell.output.contains("the menu of agy") {
        core.hear::<Printed>(|told| told.id == shell.id && told.data.contains("the menu of agy")).await;
    }
    let rows = core.ask::<accounts::Quotas>(json!({})).await;
    let row = rows.iter().find(|row| row.account_id == own.id.to_string()).unwrap();
    assert_eq!((row.status, row.error.as_deref()), (accounts::QuotaStatus::Unsupported, None));

    // Another account needs the server of Boite, which is not here.
    let personal = add(&core, "antigravity", true).await;
    let problem = core.refused::<providers::Probe>(probe(&personal)).await;
    assert_eq!(problem.message, "Antigravity is not installed on this machine.");
    assert_eq!(problem.data.unwrap()["says"], "provider-absent", "a person reads it in their language");
    let proxy = json!({ "enabled": true, "kind": "douane", "baseUrl": "https://gateway.test/v1", "dashboardUrl": "https://gateway.test" });
    let mut proxy = json!({ "subscriptionProxy": proxy });
    core.ask::<gateway::Configure>(proxy.clone()).await;
    let problem = core.refused::<providers::Probe>(probe(&own)).await;
    assert_eq!(problem.message, "Turn off the Antigravity gateway before using its CLI account.");
    proxy["subscriptionProxy"]["enabled"] = json!(false);
    core.ask::<gateway::Configure>(proxy).await;

    fs::remove_file(&agy).unwrap();
    let checked = core.ask::<accounts::Check>(json!({ "accountId": own.id, "refresh": true })).await;
    assert_eq!(checked.status, AccountStatus::Error);
    let problem = core.refused::<providers::Probe>(probe(&own)).await;
    assert_eq!(problem.message, "Reconnect the Antigravity CLI account in Providers.");
    core.call::<accounts::Remove>(of(own.id)).await;
    assert!(!shown(&core).await.available);
    assert!(list(&core).await.iter().all(|account| account.id != own.id));
    core.stop().await;
}
