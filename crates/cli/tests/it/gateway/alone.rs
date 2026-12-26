//! What a gateway does for agents whose real programs are not at hand.

use super::{listed, models};
use crate::{
    core::{Core, Folder},
    stage::Stage,
};
use api::{
    Empty,
    accounts::{self, Account, AccountStatus},
    gateway, providers,
};
use serde_json::{Value, json};
#[cfg(target_os = "linux")]
use std::{fs, path::PathBuf};

async fn start(folder: &Folder, gateway: &Stage) -> Core {
    let at = |inside: &str| folder.path().join(inside).to_string_lossy().into_owned();
    let web = gateway.url.trim_start_matches("http://").to_string();
    let env = [("HOME", at("home")), ("PATH", at("bin")), ("npm_config_prefix", at("npm")), ("BOITE_WEB", web)];
    Core::start_with(folder, env).await
}

async fn lead(core: &Core, gateway: &Stage, kind: &str) {
    lead_with(core, gateway, kind, "key-one").await;
}

pub async fn lead_with(core: &Core, gateway: &Stage, kind: &str, key: &str) {
    let url = &gateway.url;
    let proxy = json!({ "enabled": true, "kind": kind, "baseUrl": format!("{url}/v1"), "dashboardUrl": url });
    core.ask::<gateway::Configure>(json!({ "subscriptionProxy": proxy, "key": key })).await;
}

async fn add(core: &Core, provider: &str) -> Account {
    core.ask::<accounts::Add>(json!({ "providerId": provider, "label": "Own" })).await
}

fn again(account: &Account) -> Value {
    json!({ "providerId": account.provider_id, "accountId": account.id, "refresh": true })
}

async fn standing(core: &Core, account: &Account) -> AccountStatus {
    let accounts = core.call::<accounts::List>(Empty {}).await;
    accounts.into_iter().find(|known| known.id == account.id).unwrap().status
}

#[tokio::test]
async fn a_gateway_lists_models_without_the_agent() {
    let (folder, gateway) = (Folder::new(), Stage::open([]).await);
    gateway.give("/v1/models", 200, listed());
    let core = start(&folder, &gateway).await;
    lead(&core, &gateway, "cliproxyapi").await;
    let codex = add(&core, "codex").await;
    let offered = models(&core, codex.id, "codex").await;
    let offered: Vec<_> = offered.iter().map(|model| (&*model.id, model.default)).collect();
    assert_eq!(offered, [("gpt-stage", true)]);

    // A page of the gateway can repeat the key.
    let key = "key-one is wrong";
    for (status, said, expected) in [
        (503, json!(key), "Subscription proxy model discovery returned HTTP 503"),
        (200, json!({ "data": key }), "Subscription proxy model discovery expected a bounded data array"),
        (200, json!({ "data": [{ "id": "gemini-3" }] }), "Subscription proxy listed no compatible models for Codex"),
        (
            401,
            json!(key),
            "CLIProxyAPI does not accept the key Boite has for it (HTTP 401). Give it another one in Settings > Providers.",
        ),
    ] {
        gateway.give("/v1/models", status, said);
        assert_eq!(core.refused::<providers::Probe>(again(&codex)).await.message, expected);
    }
}

/// Two lists can be of the same moment, and a clock can go back.
#[tokio::test]
async fn a_list_is_read_again_whatever_the_clock_says() {
    let (folder, gateway) = (Folder::new(), Stage::open([]).await);
    gateway.give("/v1/models", 200, listed());
    let core = start(&folder, &gateway).await;
    lead(&core, &gateway, "cliproxyapi").await;
    let codex = add(&core, "codex").await;
    assert_eq!(models(&core, codex.id, "codex").await.len(), 1);
    let sql = "UPDATE documents SET data = json_set(data, '$.catalog.probedAt', ?2) WHERE id = 'models/' || ?1";
    let later = api::Time::now().0 + 3_600_000;
    assert_eq!(folder.journal().execute(sql, (codex.id.to_string(), later)).unwrap(), 1);
    gateway.give("/v1/models", 503, json!({}));
    core.refused::<providers::Probe>(again(&codex)).await;
    core.stop().await;
}

/// What an agent that only tells its variables was started with, once.
#[cfg(target_os = "linux")]
async fn told(core: &Core, account: &Account, said: &PathBuf) -> String {
    core.refused::<providers::Probe>(again(account)).await;
    let told = fs::read_to_string(said).unwrap();
    fs::remove_file(said).unwrap();
    told.replace(['\'', '"'], "")
}

/// The one folder of a gateway among those of `agent`.
#[cfg(target_os = "linux")]
fn home(folder: &Folder, agent: &str) -> PathBuf {
    let homes = fs::read_dir(folder.data().join("subscription-proxy").join(agent)).unwrap();
    let homes: Vec<_> = homes.map(|home| home.unwrap().path()).collect();
    assert_eq!(homes.len(), 1, "{homes:?}");
    homes[0].clone()
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn antigravity_keeps_a_home_of_its_own_for_each_gateway() {
    let (folder, gateway) = (Folder::new(), Stage::open([]).await);
    let said = folder.path().join("said");
    let server = folder.data().join("agents/antigravity/releases/1.0.0/agy_acp_server.par");
    crate::core::script(&server, &format!("export -p > {}\nexit 1", said.display()));
    crate::core::install(&folder.data(), "antigravity", &["agy_acp_server.par"]);
    let core = start(&folder, &gateway).await;
    lead(&core, &gateway, "douane").await;
    let own = add(&core, "antigravity").await;
    assert_eq!(own.status, AccountStatus::Ok);
    let env = told(&core, &own, &said).await;
    let home = home(&folder, "antigravity");
    for (name, value) in [
        ("GEMINI_HOME", home.to_str().unwrap()),
        ("AGY_LLM_GATEWAY_URL", &gateway.url),
        ("AGY_LLM_GATEWAY_API_KEY", "key-one"),
    ] {
        assert!(env.contains(&format!("{name}={value}\n")), "{name}: {env}");
    }
    // What the agent wrote there stays, but for a sign-in that is not the gateway's.
    let settings = home.join("antigravity-acp/settings.json");
    fs::write(&settings, r#"{"auth":{"type":"oauth-personal"},"theme":"dark"}"#).unwrap();
    told(&core, &own, &said).await;
    let kept: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(kept, json!({ "auth": { "type": "gateway" }, "theme": "dark" }));

    lead(&core, &gateway, "cliproxyapi").await;
    assert_eq!(standing(&core, &own).await, AccountStatus::Unauthenticated);
    assert!(!told(&core, &own, &said).await.contains("AGY_LLM_GATEWAY"));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn muse_goes_through_a_gateway_that_has_a_plan_of_meta() {
    let (folder, gateway) = (Folder::new(), Stage::open([]).await);
    let said = folder.path().join("said");
    let program = folder.path().join("home/.local/bin/muse");
    crate::core::script(&program, &format!("export -p > {}\nexit 1", said.display()));
    let plans = |provider: &str| {
        let seat = json!({ "id": "seat", "label": "Subscription", "accounts": 1, "status": "ready", "windows": [], "credits": [] });
        json!({ "providers": [{ "provider": provider, "name": "Muse", "entries": [seat] }] })
    };
    gateway.give("/v1/quotas", 200, plans("meta"));
    let core = start(&folder, &gateway).await;
    lead(&core, &gateway, "douane").await;
    let own = add(&core, "muse").await;
    // An older gateway has the plan, and not the pages that the program asks for.
    let env = told(&core, &own, &said).await;
    assert!(!env.contains("META_API_KEY"), "{env}");
    assert_eq!(standing(&core, &own).await, AccountStatus::Unauthenticated);

    let model = json!({ "id": "muse-1", "metadata": { "muse-code": { "name": "Muse 1" } } });
    gateway.give("/muse-code/models", 200, json!({ "data": [model] }));
    gateway.give("/muse-code/responses", 405, json!({}));
    core.ask::<gateway::Quotas>(json!({ "refresh": true })).await;
    assert_eq!(standing(&core, &own).await, AccountStatus::Ok);
    let env = told(&core, &own, &said).await;
    let home = home(&folder, "muse");
    let config = format!("XDG_CONFIG_HOME={}\n", home.display());
    assert!(env.contains(&config) && env.contains("META_API_KEY=key-one\n"), "{env}");
    let settings: Value = serde_json::from_slice(&fs::read(home.join("muse/settings.json")).unwrap()).unwrap();
    let to = json!({ "base_url": format!("{}/muse-code", gateway.url), "auth": "bearer" });
    assert_eq!(settings, json!({ "schema_version": 1, "endpoint_transport": to }));

    gateway.give("/v1/quotas", 200, plans("opencode_go"));
    core.ask::<gateway::Quotas>(json!({ "refresh": true })).await;
    assert_eq!(standing(&core, &own).await, AccountStatus::Unauthenticated);
}

/// No variable holds a long list, and in the sandbox of BoiteOS an agent sees its own folder, not the one of Boite.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn opencode_finds_a_long_list_beside_its_own_configuration() {
    let (folder, gateway) = (Folder::new(), Stage::open([]).await);
    let said = folder.path().join("said");
    let program = folder.path().join("npm/lib/node_modules/opencode-ai/bin/opencode.exe");
    crate::core::script(&program, &format!("export -p > {}\nexit 1", said.display()));
    let row =
        |id: String| json!({ "id": id, "supported_endpoint_types": ["openai"], "thinking": { "levels": ["low"] } });
    let list = |count| json!({ "data": (0..count).map(|at| row(format!("stage/kimi-{at}"))).collect::<Vec<_>>() });
    let core = start(&folder, &gateway).await;
    gateway.give("/v1/models", 200, list(2));
    lead(&core, &gateway, "douane").await;
    let own = add(&core, "opencode").await;
    // The list of the gateway is enough, whatever became of the program.
    let started = async || {
        core.ask::<providers::Probe>(again(&own)).await;
        fs::read_to_string(&said).unwrap().replace(['\'', '"'], "")
    };
    let env = started().await;
    assert!(env.contains("stage/kimi-1") && !env.contains("OPENCODE_CONFIG="), "{env}");

    gateway.give("/v1/models", 200, list(300));
    let env = started().await;
    assert!(!env.contains("stage/kimi-1"), "{env}");
    let file = PathBuf::from(own.isolation_dir.as_ref().unwrap()).join("opencode/boite-gateway-opencode-douane.json");
    assert!(env.contains(&format!("OPENCODE_CONFIG={}\n", file.display())), "{env}");
    let kept: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept["provider"]["douane"]["models"].as_object().unwrap().len(), 300);
    core.stop().await;
}
