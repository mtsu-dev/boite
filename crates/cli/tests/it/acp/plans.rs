//! What is left of the plans of Grok and Antigravity: the programs are scripts, and the whole internet is a [`Stage`].

use crate::{
    core::{Core, Folder, script, write},
    stage::Stage,
};
use api::accounts::{self, Quota, QuotaStatus};
use serde_json::{Value, json};
use std::fs;

async fn open(folder: &Folder, web: &Stage) -> Core {
    let home = folder.path().join("home").to_string_lossy().into_owned();
    let env = [("HOME", home), ("BOITE_WEB", web.url.trim_start_matches("http://").into())];
    Core::start_with(folder, env).await
}

async fn plan(core: &Core, provider: &str) -> Quota {
    let quotas = core.call::<accounts::Quotas>(accounts::QuotasParams::default()).await;
    quotas.into_iter().find(|quota| quota.provider_id == provider).unwrap()
}

fn windows(quota: &Quota) -> Vec<(&str, f64)> {
    assert_eq!((quota.status, &quota.error), (QuotaStatus::Ready, &None));
    quota.limits.windows.iter().map(|window| (&*window.label, window.used_percent)).collect()
}

#[tokio::test]
async fn the_login_of_grok_is_renewed_where_grok_looks_for_it() {
    let (folder, web) = (Folder::new(), Stage::open([]).await);
    script(&folder.path().join("bin/grok"), "exit 1");
    let scope = "https://auth.x.ai::one";
    let login = json!({ "key": "old", "refresh_token": "once", "oidc_client_id": "client", "email": "a@test.example",
        "oidc_issuer": "https://auth.x.ai", "expires_at": "2026-01-01T00:00:00Z" });
    write(folder.path(), "home/.grok/auth.json", json!({ scope: login }).to_string());
    web.give("/oauth2/token", 200, json!({ "access_token": "new", "refresh_token": "twice", "expires_in": 3600 }));
    let period = json!({ "creditUsagePercent": 25, "currentPeriod": { "end": "2099-01-01T00:00:00Z" } });
    web.give("/v1/billing", 200, json!({ "config": period }));

    let core = open(&folder, &web).await;
    assert_eq!(windows(&plan(&core, "grok").await), [("Credits", 25.0)]);
    let calls = web.calls();
    let asked: Vec<_> = calls.iter().map(|call| (&*call.what, call.header("authorization"))).collect();
    assert_eq!(asked, [("POST /oauth2/token", ""), ("GET /v1/billing?format=credits", "Bearer new")]);
    let kept = fs::read_to_string(folder.path().join("home/.grok/auth.json")).unwrap();
    let kept = &serde_json::from_str::<Value>(&kept).unwrap()[scope];
    let said = ["key", "refresh_token", "email"].map(|field| kept[field].as_str().unwrap());
    assert_eq!(said, ["new", "twice", "a@test.example"]);
    assert!(kept["expires_at"].as_str().unwrap() > "2026-12-01T00:00:00", "{kept}");
    core.stop().await;
}

#[tokio::test]
async fn the_plan_of_antigravity_is_read_without_its_server() {
    let (folder, web) = (Folder::new(), Stage::open([]).await);
    let core = open(&folder, &web).await;
    let (provider_id, label) = ("antigravity".into(), "Mine".into());
    let asked = accounts::AddParams { provider_id, label, use_default_location: false, antigravity_cli: None };
    let home = core.call::<accounts::Add>(asked).await.isolation_dir.unwrap();
    let unknown = plan(&core, "antigravity").await;
    assert_eq!(unknown.error.as_deref(), Some("Sign in to Antigravity in Providers to see its limits."));

    let sign_in = json!({ "client_id": "c", "client_secret": "s", "refresh_token": "r", "project_id": "p" });
    write(home.as_ref(), "antigravity-acp/acp_token.json", sign_in.to_string());
    web.give("/token", 200, json!({ "access_token": "short", "expires_in": 3600 }));
    let bucket = |window: &str, left: f64| {
        json!({ "bucketId": format!("gemini-{window}"), "displayName": window, "window": window, "remainingFraction": left,
            "resetTime": "2099-01-01T00:00:00Z" })
    };
    let group = json!({ "displayName": "Gemini", "buckets": [bucket("weekly", 0.75), bucket("5h", 0.5)] });
    web.give("/v1internal:retrieveUserQuotaSummary", 200, json!({ "groups": [group] }));
    let sql = "UPDATE documents SET data = json_set(data, '$.asked', 1) WHERE data ->> '$.asked' IS NOT NULL";
    folder.journal().execute(sql, []).unwrap();
    web.calls();
    assert_eq!(windows(&plan(&core, "antigravity").await).len(), 2);
    let told: Vec<_> = web.calls().iter().map(|call| call.header("authorization").to_string()).collect();
    assert_eq!(told, ["", "Bearer short", "Bearer short"], "both servers are asked");
    core.stop().await;
}
