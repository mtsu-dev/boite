//! The plan of an Antigravity account, whose models of Gemini and others are limited apart. Its server is a script.

use super::{Machine, look, of, used, write};
use crate::core::{Core, install, script};
use api::{
    Time,
    accounts::{Period, QuotaAlert, QuotaStatus, SetAlert, SetAlertParams},
    threads::Updated,
    turns::TurnStatus,
};
use serde_json::json;
use std::{env::consts::EXE_SUFFIX, path::Path};

const SUMMARY: &str = "/v1internal:retrieveUserQuotaSummary";
const MODELS: &str = "/v1internal:fetchAvailableModels";

/// It has no quota left, and does not say until when.
const SERVER: &str = r#"
say() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
while read -r line; do
    id=${line#*\"id\":}; id=${id%%[,\}]*}
    case "$line" in
        *'"initialize"'*) say '{"protocolVersion":1,"agentCapabilities":{}}' ;;
        *'"session/new"'*) say '{"sessionId":"s","models":{"availableModels":[{"modelId":"gemini-4-neon"},{"modelId":"claude-opus-5-6"}]}}' ;;
        *'"session/prompt"'*) say '{"stopReason":"refusal"}' ;;
        *'"id":'*) say '{}' ;;
    esac
done"#;

/// A machine where Antigravity is signed in, and Google forgets Gemini in its summary.
async fn open() -> (Machine, Core) {
    let machine = Machine::new().await;
    let data = machine.folder.data();
    let program = if cfg!(windows) { "agy_acp_server" } else { "agy_acp_server.par" };
    script(&data.join("agents/antigravity/releases/1.0.0").join(program), SERVER);
    install(&data, "antigravity", &[&format!("{program}{EXE_SUFFIX}")]);
    machine.web.give("/token", 200, json!({ "access_token": "lent", "expires_in": 3600 }));
    let others = json!({ "bucketId": "3p-5h", "window": "5h", "remainingFraction": 0.75 });
    machine.web.give(SUMMARY, 200, json!({ "buckets": [others] }));
    let core = machine.core().await;
    let home = core.account("antigravity").await.unwrap().isolation_dir.unwrap();
    let token = json!({ "client_id": "a", "client_secret": "b", "refresh_token": "c" });
    write(&Path::new(&home).join("antigravity-acp/acp_token.json"), &token);
    (machine, core)
}

#[tokio::test]
async fn a_conversation_waits_for_the_gemini_that_a_summary_forgets() {
    let (machine, mut core) = open().await;
    // Nothing left is a fraction that is not there.
    let spent = json!({ "quotaInfo": { "resetTime": "2099-01-01T00:00:00Z" } });
    machine.web.give(MODELS, 200, json!({ "models": { "gemini-4-neon": spent } }));
    let thread = core.thread_with(&machine.folder, "antigravity").await.id;
    core.change(thread, json!({ "model": "gemini-4-neon" })).await;
    assert_eq!(core.turn(thread, "work").await.status, TurnStatus::Error);
    let until = |told: &Updated| told.0.read().unwrap().retry?.resets_at;
    let told = core.hear::<Updated>(|told| until(told).is_some()).await;
    assert_eq!(until(&told), Some(Time(4_070_908_800_000)));
    let quotas = look(&core).await;
    assert_eq!(used(of(&quotas, "antigravity")), [("Claude and GPT · 5 hours", 25.0), ("Gemini · Quota", 100.0)]);
    let calls = machine.web.calls();
    let asked = calls.iter().find(|call| call.what.contains(SUMMARY)).unwrap();
    let agent = asked.header("user-agent");
    assert!(agent.starts_with("antigravity/acp/") && agent.contains("; host_path=boite/"), "{agent}");
    core.stop().await;
}

#[tokio::test]
async fn a_failure_leaves_the_limits_that_it_hides() {
    let (machine, core) = open().await;
    let left = json!({ "quotaInfo": { "remainingFraction": 0.25 } });
    machine.web.give(MODELS, 200, json!({ "models": { "gemini-4-neon": left } }));
    let shown = [("Claude and GPT · 5 hours", 25.0), ("Gemini · Quota", 75.0)];
    let quotas = look(&core).await;
    assert_eq!(
        (of(&quotas, "antigravity").status, used(of(&quotas, "antigravity"))),
        (QuotaStatus::Ready, shown.into())
    );
    let account_id = of(&quotas, "antigravity").account_id.clone();
    core.call::<SetAlert>(SetAlertParams { account_id, period: Period::FiveHour, thresholds: vec![60] }).await;
    core.stop().await;

    machine.age();
    machine.web.give(MODELS, 429, json!({}));
    machine.web.give(
        SUMMARY,
        200,
        json!({ "buckets": [{ "bucketId": "3p-5h", "window": "5h", "remainingFraction": 0.5 }] }),
    );
    let mut core = machine.core().await;
    let quotas = look(&core).await;
    let row = of(&quotas, "antigravity");
    let shown = [("Claude and GPT · 5 hours", 50.0), ("Gemini · Quota", 75.0)];
    assert_eq!((row.status, used(row)), (QuotaStatus::Ready, shown.into()));
    assert_eq!(row.error.as_deref(), Some("Antigravity usage returned HTTP 429. Retry in five minutes."));
    let told = core.hear::<QuotaAlert>(|_| true).await;
    assert_eq!((&*told.window.id, told.threshold), ("3p-5h", 60));
    core.stop().await;
}

#[tokio::test]
async fn a_failure_for_gemini_leaves_the_room_of_the_others() {
    let (machine, mut core) = open().await;
    machine.web.give(MODELS, 429, json!({}));
    look(&core).await;
    // The others are used up right after a reading that said they were not.
    let spent =
        json!({ "bucketId": "3p-5h", "window": "5h", "remainingFraction": 0, "resetTime": "2099-01-01T00:00:00Z" });
    machine.web.give(SUMMARY, 200, json!({ "buckets": [spent] }));
    let thread = core.thread_with(&machine.folder, "antigravity").await.id;
    core.change(thread, json!({ "model": "claude-opus-5-6" })).await;
    assert_eq!(core.turn(thread, "work").await.status, TurnStatus::Error);
    let until = |told: &Updated| told.0.read().unwrap().retry?.resets_at;
    let told = core.hear::<Updated>(|told| until(told).is_some()).await;
    assert_eq!(until(&told), Some(Time(4_070_908_800_000)));
    core.stop().await;
}
