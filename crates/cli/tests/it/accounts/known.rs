//! Who an account is, which only its agent knows, and which accounts can go.

use super::{add, agent, list, of};
use crate::{
    core::{Core, Folder, soon},
    providers::{alone, script},
};
use api::accounts::{self, Account, AccountStatus, CheckParams, Updated};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// Claude Code, as far as its login goes.
const CLAUDE: &str = r#"case "$*" in
    *"auth status --json"*) read -r who < "$HERMES_HOME/who.json"; echo "$who";;
    *) exit 1;;
esac"#;

fn write(folder: &str, name: &str, what: &Value) {
    fs::write(Path::new(folder).join(name), what.to_string()).unwrap();
}

async fn claude(folder: &Folder) -> Core {
    let program = folder.path().join("claude");
    script(&program, CLAUDE);
    let profile = json!({
        "executable": [{ "kind": "file", "value": program }], "isolation": { "HERMES_HOME": "{isolationDir}" },
    });
    let profiles = json!({ std::env::consts::OS: profile });
    agent(folder, "knower", json!({ "protocol": "claude-sdk", "profiles": profiles }));
    alone(folder).await
}

#[tokio::test]
async fn an_agent_knows_who_its_account_is() {
    let folder = Folder::new();
    let core = claude(&folder).await;
    let Account { id, isolation_dir, .. } = add(&core, "knower", true).await;
    let own = isolation_dir.unwrap();
    let check = async || core.client.call::<accounts::Check>(&CheckParams { account_id: id, refresh: true }).await;
    let told = |account: &Account| (account.status, account.identity.clone());

    write(&own, "who.json", &json!({ "loggedIn": true, "email": "me@example.com" }));
    let first = check().await.unwrap();
    assert_eq!(told(&first), (AccountStatus::Ok, Some("me@example.com".into())), "whatever its files say");
    let again = check().await.unwrap();
    assert_eq!(again.login_revision, first.login_revision);
    write(&own, "who.json", &json!({ "loggedIn": true, "email": "you@example.com" }));
    let other = check().await.unwrap();
    assert_ne!(other.login_revision, first.login_revision, "what was known of the other one holds no more");

    write(&own, "who.json", &json!("no word of it"));
    let refused = check().await.unwrap_err();
    assert!(refused.message.contains("connection check failed: Claude did not return"), "{}", refused.message);
    assert_eq!(told(&list(&core).await.pop().unwrap()), (AccountStatus::Error, None));
    write(&own, "who.json", &json!({ "loggedIn": false, "email": "you@example.com" }));
    assert_eq!(told(&check().await.unwrap()), (AccountStatus::Unauthenticated, None));
    core.stop().await;

    // Nobody asks, but a client shows it.
    write(&own, "auth.json", &json!({}));
    write(&own, "who.json", &json!({ "loggedIn": true, "email": "me@example.com" }));
    let mut core = alone(&folder).await;
    let shown = list(&core).await.into_iter().find(|account| account.id == id).unwrap();
    assert_eq!(told(&shown), (AccountStatus::Ok, None));
    core.hear::<Updated>(|event| event.0.id == id && event.0.identity.as_deref() == Some("me@example.com")).await;
    core.stop().await;
}

#[tokio::test]
async fn an_account_that_something_needs_stays() {
    let folder = Folder::new();
    let core = claude(&folder).await;
    let (used, resting) = (add(&core, "knower", true).await, add(&core, "knower", true).await);
    core.stop().await;

    // An agent that Boite had once, with a login of its own.
    let retired = api::AccountId::new();
    let its = folder.data().join("accounts").join(retired.to_string());
    fs::create_dir_all(&its).unwrap();
    let row = Account { id: retired, provider_id: "antigravity-cli".into(), ..resting.clone() };
    let sql = "INSERT INTO accounts (id, data) VALUES (?1, ?2)";
    let text = serde_json::to_string(&row).unwrap();
    folder.journal().execute(sql, (retired.to_string(), text)).unwrap();

    let core = alone(&folder).await;
    assert!(list(&core).await.iter().all(|account| account.id != retired));
    soon("its folder goes", async || !its.exists()).await;
    let selection = json!({ "providerId": "knower", "accountId": used.id, "model": "default", "effort": null,
        "permissionMode": "default" });
    let mochi = json!({ "name": "Watcher", "domain": "", "instructions": "", "avatar": "", "selection": selection });
    core.ask::<api::mochis::Save>(json!({ "value": mochi })).await;
    let refused = core.client.call::<accounts::Remove>(&of(used.id)).await.unwrap_err();
    assert!(refused.message.contains("used by a mochi"), "{}", refused.message);
    core.call::<accounts::Remove>(of(resting.id)).await;
    assert!(!Path::new(&resting.isolation_dir.unwrap()).exists());
    core.stop().await;
}
