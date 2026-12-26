//! The plans whose provider is asked with the login that another agent keeps.

use super::{Machine, look, of, used, write};
use crate::{
    accounts::add,
    core::{script, soon},
    devices::{Browser, Phone, delivery},
};
use api::{
    accounts::{self, Period, QuotaStatus},
    devices::{Pair, PairParams},
    gateway, installs, push,
    questions::Asked,
};
use client::Client;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{fs, path::Path};
use tokio::net::TcpListener;

fn read(file: &Path) -> Value {
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

#[tokio::test]
async fn a_login_that_is_over_is_renewed_as_its_agent_does() {
    let machine = Machine::new().await;
    let login = machine.folder.path().join("home/.grok/auth.json");
    script(&machine.folder.path().join("bin/grok"), "exit 1");
    let old = json!({ "key": "old", "refresh_token": "first", "oidc_client_id": "grok", "oidc_issuer": "https://auth.x.ai",
        "expires_at": "2020-01-01T00:00:00Z", "email": "me@example.com" });
    write(&login, &json!({ "https://auth.x.ai::grok": old, "other": { "key": "never" } }));
    machine.web.give("/v1/billing", 200, json!({ "config": { "creditUsagePercent": 42 } }));
    let renewed = json!({ "access_token": "new", "refresh_token": "second", "expires_in": 3600 });
    machine.web.give("/oauth2/token", 200, renewed);
    let core = machine.core().await;
    let quotas = look(&core).await;
    assert_eq!((of(&quotas, "grok").status, used(of(&quotas, "grok"))), (QuotaStatus::Ready, vec![("Credits", 42.0)]));
    let calls = machine.web.calls();
    let billing = calls.iter().find(|call| call.what.contains("billing")).unwrap();
    assert_eq!(billing.header("authorization"), "Bearer new");
    let kept = read(&login);
    let mine = &kept["https://auth.x.ai::grok"];
    assert_eq!(
        (&mine["key"], &mine["refresh_token"], &mine["email"]),
        (&json!("new"), &json!("second"), &json!("me@example.com"))
    );
    assert_eq!(kept["other"]["key"], "never");
    core.stop().await;

    // The provider takes back a login that should still last, and then the one that comes instead.
    machine.age();
    machine.web.give("/v1/billing", 401, json!({}));
    let core = machine.core().await;
    let row = look(&core).await.into_iter().find(|quota| quota.provider_id == "grok").unwrap();
    assert_eq!((row.status, used(&row).len()), (QuotaStatus::Unavailable, 1), "what was known stays");
    assert!(row.error.unwrap().contains("Reconnect in Providers"));
    assert_eq!(row.said.unwrap()["says"], "limits-signed-out", "a person reads it in their language");
    assert_eq!((machine.asked("/oauth2/token"), read(&login)["other"]["key"].clone()), (1, json!("never")));
    core.stop().await;
}

#[tokio::test]
async fn a_plan_is_read_with_the_key_that_an_agent_keeps() {
    let machine = Machine::new().await;
    let at = |inside: &str| machine.folder.path().join(inside);
    script(&at("bin/opencode"), "echo 1.2.3");
    script(&at("bin/opencode2"), "echo 2.0.0");
    write(
        &at("home/.local/share/opencode/auth.json"),
        &json!({ "opencode-go": { "type": "api", "key": "of-the-first" } }),
    );
    let window = |percent: u32| json!({ "percent": percent, "resetInSec": 60 });
    machine.web.give("/zen/go/v1/usage", 200, json!({ "usage": { "rolling": window(5), "monthly": window(7) } }));
    machine.web.give("/token", 200, json!({ "access_token": "lent", "expires_in": 3600 }));
    let bucket = json!({ "bucketId": "gemini-5h", "window": "5h", "remainingFraction": 0.25 });
    machine.web.give("/v1internal:retrieveUserQuotaSummary", 200, json!({ "buckets": [bucket] }));
    let core = machine.core().await;
    core.call::<installs::Updates>(api::Refresh { refresh: true }).await;

    let google = add(&core, "antigravity", true).await.isolation_dir.unwrap();
    let token = json!({ "client_id": "a", "client_secret": "b", "refresh_token": "c", "project_id": "d" });
    write(&Path::new(&google).join("antigravity-acp/acp_token.json"), &token);
    let second = add(&core, "opencode-v2", true).await.isolation_dir.unwrap();
    fs::create_dir_all(Path::new(&second).join("opencode")).unwrap();
    let base = Connection::open(Path::new(&second).join("opencode/opencode.db")).unwrap();
    let table = "CREATE TABLE credential (integration_id TEXT, active INTEGER, time_updated INTEGER, value TEXT)";
    base.execute(table, []).unwrap();
    let key = json!({ "type": "key", "key": "of-the-second" }).to_string();
    base.execute("INSERT INTO credential VALUES ('opencode-go', 1, 1, ?1)", [key]).unwrap();

    let quotas = look(&core).await;
    let shown = [("5 hours", 5.0), ("Monthly", 7.0)];
    assert_eq!(used(of(&quotas, "opencode")), shown, "{:?}", of(&quotas, "opencode"));
    let own = quotas.iter().find(|quota| quota.provider_id == "opencode-v2" && quota.status == QuotaStatus::Ready);
    assert_eq!(used(own.unwrap()), shown);
    assert_eq!(used(of(&quotas, "antigravity")), [("Gemini · 5 hours", 75.0)], "{:?}", of(&quotas, "antigravity"));
    let calls = machine.web.calls();
    let keys = |path: &str| {
        let calls = calls.iter().filter(|call| call.what.contains(path));
        let mut keys: Vec<_> = calls.map(|call| call.header("authorization").to_string()).collect();
        keys.sort();
        keys
    };
    assert_eq!(keys("/zen/go"), ["Bearer of-the-first", "Bearer of-the-second"]);
    assert_eq!(keys("retrieveUserQuotaSummary"), ["Bearer lent", "Bearer lent"], "both servers");
    core.stop().await;
}

#[tokio::test]
async fn claude_code_answers_where_it_has_no_file() {
    let machine = Machine::new().await;
    fs::remove_file(machine.folder.path().join("home/.claude/.credentials.json")).unwrap();
    let plan = json!({ "rate_limits_available": true, "rate_limits": { "five_hour": { "utilization": 9, "resets_at": null } } });
    let answer = json!({ "type": "control_response",
        "response": { "subtype": "success", "request_id": "cedar_ember", "response": plan } });
    let program = format!(r#"while read -r line; do case "$line" in *get_usage*) echo '{answer}';; esac; done"#);
    script(&machine.folder.path().join("bin/claude"), &program);
    let core = machine.core().await;
    add(&core, "claude", true).await;
    let quotas = look(&core).await;
    let is_ready = |quota: &&accounts::Quota| quota.provider_id == "claude" && quota.status == QuotaStatus::Ready;
    let row = quotas.iter().find(is_ready).unwrap_or_else(|| panic!("{quotas:?}"));
    assert_eq!(used(row), [("5 hours", 9.0)]);
    assert_eq!(machine.asked("/api/oauth"), 0);
    core.stop().await;
}

/// The server has renewed the login as it answers, and the old one is worth nothing any more.
#[tokio::test]
async fn claude_code_writes_down_a_login_it_was_renewing_before_it_ends() {
    let machine = Machine::new().await;
    fs::remove_file(machine.folder.path().join("home/.claude/.credentials.json")).unwrap();
    let answer = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": "cedar_ember",
        "response": { "rate_limits_available": true, "rate_limits": {} } } });
    let login = machine.folder.path().join("renewed");
    let program = format!(
        r#"while read -r line; do case "$line" in *get_usage*) echo '{answer}';; esac; done
        sleep 0.5
        echo new > "{}""#,
        login.display()
    );
    script(&machine.folder.path().join("bin/claude"), &program);
    let core = machine.core().await;
    add(&core, "claude", true).await;
    look(&core).await;
    soon("the login is written", async || fs::read_to_string(&login).is_ok_and(|text| text.trim() == "new")).await;
    core.stop().await;
}

/// The client finds its own words for these sentences, so they are what they were to the letter.
#[tokio::test]
async fn a_gateway_that_gives_no_quotas_says_why() {
    let machine = Machine::new().await;
    machine.web.give("/v1/quotas", 503, json!({}));
    let core = machine.core().await;
    let said = async |address: &str| {
        let proxy =
            json!({ "enabled": true, "kind": "douane", "baseUrl": format!("{address}/v1"), "dashboardUrl": address });
        core.ask::<gateway::Configure>(json!({ "subscriptionProxy": proxy, "key": "key-of-the-test" })).await;
        core.call::<gateway::Quotas>(api::Refresh { refresh: true }).await.error.unwrap()
    };
    assert_eq!(said("http://gateway.example").await, "Douane quotas returned HTTP 503.");
    // The key goes to no other address than the one its owner gave.
    machine.web.give("/moved/v1/quotas", 302, json!({}));
    assert_eq!(said("http://gateway.example/moved").await, "Douane quotas could not reach the configured API URL.");
    core.stop().await;
}

#[tokio::test]
async fn what_is_read_of_somebody_who_left_is_nobodys() {
    let machine = Machine::new().await;
    let home = machine.folder.path().join("home/.codex");
    let is = |email: &str| write(&home.join("who.json"), &json!({ "account": { "email": email } }));
    is("one@example.com");
    let core = machine.core().await;
    let id = core.account("codex").await.unwrap().id;
    let check = async || core.ask::<accounts::Check>(json!({ "accountId": id, "refresh": true })).await;
    let first = check().await;

    // Another person signs in with the agent itself while the plan of the one before is read.
    fs::write(home.join("hold"), "").unwrap();
    let client = core.client.clone();
    let meanwhile = async {
        soon("the plan is asked for", async || home.join("held").exists()).await;
        is("two@example.com");
        let window = json!({ "usedPercent": 7, "windowDurationMins": 300, "resetsAt": 4_070_908_800_i64 });
        write(&home.join("limits.json"), &json!({ "rateLimits": { "primary": window } }));
        let second = check().await;
        // Whoever looks now does not wait for what is asked of the one before.
        assert_eq!(used(of(&look(&core).await, "codex")), [("5 hours", 7.0)]);
        fs::remove_file(home.join("held")).unwrap();
        second
    };
    let params = accounts::QuotasParams::default();
    let (quotas, second) = tokio::join!(client.call::<accounts::Quotas>(&params), meanwhile);
    assert_eq!(second.identity.as_deref(), Some("two@example.com"));
    assert_ne!(first.login_revision, second.login_revision);
    assert_eq!(used(of(&quotas.unwrap(), "codex")), [("5 hours", 7.0)], "that of the one before is dropped");
    core.stop().await;
}

#[tokio::test]
async fn what_went_wrong_goes_with_a_login_that_works_again() {
    let machine = Machine::new().await;
    let login = machine.folder.path().join("home/.claude/.credentials.json");
    machine.web.give("/api/oauth/usage", 401, json!({}));
    let core = machine.core().await;
    let row = async || of(&look(&core).await, "claude").clone();
    assert_eq!(row().await.status, QuotaStatus::Unavailable);
    let account = core.account("claude").await.unwrap().id;
    let check = async || core.ask::<accounts::Check>(json!({ "accountId": account, "refresh": false })).await.status;

    // The person signs out and in again with the agent itself.
    let kept = read(&login);
    fs::remove_file(&login).unwrap();
    // Unknown where Claude Code can keep it somewhere else.
    assert_ne!(check().await, accounts::AccountStatus::Ok);
    write(&login, &kept);
    assert_eq!(check().await, accounts::AccountStatus::Ok);
    machine.web.give("/api/oauth/usage", 200, super::claude(12.0));
    assert_eq!(row().await.status, QuotaStatus::Ready, "nobody has to wait for it");
    core.stop().await;
}

/// An agent is started to say how far an account is.
#[tokio::test]
async fn an_alert_reads_the_account_it_is_about_alone() {
    let machine = Machine::new().await;
    let mut core = machine.core().await;
    look(&core).await;
    let account_id = core.account("codex").await.unwrap().id.to_string();
    let params = accounts::SetAlertParams { account_id, period: Period::Weekly, thresholds: vec![20] };
    core.call::<accounts::SetAlert>(params).await;
    machine.web.calls();

    let home = machine.folder.path().join("home/.codex");
    let window = json!({ "usedPercent": 85, "windowDurationMins": 10080, "resetsAt": 4_070_908_800_i64 });
    write(&home.join("limits.json"), &json!({ "rateLimits": { "secondary": window } }));
    fs::write(home.join("hold"), "").unwrap();
    machine.is_time(&core).await;
    soon("the plan is asked for", async || home.join("held").exists()).await;
    fs::remove_file(home.join("held")).unwrap();
    assert_eq!(core.hear::<accounts::QuotaAlert>(|_| true).await.provider_id, "codex");
    core.stop().await;
    assert_eq!(machine.asked("/api/oauth/usage"), 0, "nobody wants to hear of that one");
}

/// The number on the icon of a phone is that of the last notification.
#[tokio::test]
async fn an_alert_says_how_many_conversations_wait() {
    let mut machine = Machine::new().await;
    let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
    machine.web.url = format!("http://{}", service.local_addr().unwrap());
    // Nobody answers for it there.
    fs::remove_file(machine.folder.path().join("home/.claude/.credentials.json")).unwrap();
    let mut core = machine.core().await;
    look(&core).await;
    let account_id = core.account("codex").await.unwrap().id.to_string();
    let params = accounts::SetAlertParams { account_id, period: Period::Weekly, thresholds: vec![20] };
    core.call::<accounts::SetAlert>(params).await;
    let waits = core.thread(&machine.folder).await.id;
    core.prompt(waits, "/ask Which one?").await;
    core.hear::<Asked>(|_| true).await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let (phone, _, _events) = Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap();
    let browser = Browser::new();
    phone.call::<push::Subscribe>(&browser.subscription()).await.unwrap();

    let window = json!({ "usedPercent": 85, "windowDurationMins": 10080, "resetsAt": 4_070_908_800_i64 });
    write(&machine.folder.path().join("home/.codex/limits.json"), &json!({ "rateLimits": { "secondary": window } }));
    machine.is_time(&core).await;
    let told = browser.open(&delivery(&service, 201).await.1);
    assert_eq!((told.kind, told.badge), (Some(push::Kind::Limits), Some(1)), "{}", told.body);
    core.stop().await;
}
