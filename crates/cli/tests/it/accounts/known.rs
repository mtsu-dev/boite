//! Who an account is, which only its agent knows, and which accounts can go.

use super::{add, agent, list, of};
use crate::{
    core::{Core, Folder, script, soon},
    providers::alone,
};
use api::accounts::{self, Account, AccountStatus, CheckParams, Updated};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

/// Claude Code, as far as its login goes: it knows who that is, and no prompt gets past it.
const CLAUDE: &str = r#"case "$*" in *"auth status --json"*)
    : > "$HERMES_HOME/asked"
    read -r who < "$HERMES_HOME/who.json"
    echo "$who"
    exit;;
esac
value() { it=${line#*"\"$1\":\""}; it=${it%%\"*}; }
while read -r line; do case "$line" in
    *'"initialize"'*)
        value request_id
        echo '{"type":"control_response","response":{"subtype":"success","request_id":"'$it'","response":{}}}';;
    *'"type":"user"'*)
        value uuid
        echo '{"type":"command_lifecycle","command_uuid":"'$it'","state":"started"}'
        echo '{"type":"assistant","error":"authentication_failed","message":{"content":[]}}'
        echo '{"type":"result","subtype":"success","is_error":true,"api_error_status":401,"result":"Invalid API key"}';;
esac; done"#;

fn write(folder: &str, name: &str, what: &Value) {
    fs::write(Path::new(folder).join(name), what.to_string()).unwrap();
}

async fn claude(folder: &Folder) -> Core {
    let program = script(&folder.path().join("claude"), CLAUDE);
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

    fs::remove_file(folder.path().join("claude")).unwrap();
    let core = alone(&folder).await;
    let away = core.refused::<accounts::Check>(json!({ "accountId": id, "refresh": true })).await;
    assert!(away.message.contains("is not installed on this machine"), "{}", away.message);
    let left = list(&core).await.into_iter().find(|account| account.id == id).unwrap();
    assert_eq!(told(&left), (AccountStatus::Ok, Some("me@example.com".into())), "nobody said otherwise");
    core.stop().await;
}

#[tokio::test]
async fn a_turn_that_is_refused_is_newer_than_the_check_it_meets() {
    let folder = Folder::new();
    let core = claude(&folder).await;
    let Account { id, isolation_dir, .. } = add(&core, "knower", true).await;
    let own = isolation_dir.unwrap();
    let who = Path::new(&own).join("who.json");
    let signed_in = json!({ "loggedIn": true, "email": "me@example.com" });
    let check = async || core.call::<accounts::Check>(CheckParams { account_id: id, refresh: true }).await.status;
    write(&own, "who.json", &signed_in);
    assert_eq!(check().await, AccountStatus::Ok);
    let thread = core.thread_with(&folder, "knower").await.id;
    core.change(thread, json!({ "accountId": id })).await;

    // Its agent is asked, and answers only once it refused a prompt.
    for file in ["who.json", "asked"] {
        fs::remove_file(Path::new(&own).join(file)).unwrap();
    }
    assert!(Command::new("mkfifo").arg(&who).status().unwrap().success());
    let refused = async {
        soon("the agent is asked", async || Path::new(&own).join("asked").exists()).await;
        core.prompt(thread, "hello").await;
        let status = async || list(&core).await.into_iter().find(|account| account.id == id).unwrap().status;
        soon("the prompt is refused", async || status().await == AccountStatus::Unauthenticated).await;
        write(&own, "who.json", &signed_in);
    };
    let (checked, ()) = tokio::join!(check(), refused);
    assert_eq!(checked, AccountStatus::Unauthenticated, "what it said is older");

    fs::remove_file(&who).unwrap();
    write(&own, "who.json", &signed_in);
    assert_eq!(check().await, AccountStatus::Ok);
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
