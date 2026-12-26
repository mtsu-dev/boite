//! The resets that a plan has in reserve. One that is spent does not come back, so none is without its owner's word, nor
//! twice for one word.

use super::{Machine, claude, codex, look, of, used, write};
use crate::core::{Core, script, soon};
use api::{
    accounts::{self, QuotaStatus, ResetOutcome, ResetQuotaParams},
    installs,
};
use serde_json::{Value, json};
use std::fs;

const USAGE: &str = "/api/oauth/usage";
const CLAIM: &str = "/api/organizations/org-of-the-test/reset_rate_limits";

/// A plan with those in reserve, each with the moment it is lost.
fn plan(used: f64, resets: &[(&str, &str)]) -> Value {
    let grant = |(id, ends): &(&str, &str)| json!({ "id": id, "resets_left": 1, "usable_now": true, "ends_at": ends });
    let mut plan = claude(used);
    plan["cedar_ember"] = json!({ "eligible": true, "grants": resets.iter().map(grant).collect::<Vec<_>>() });
    plan
}

/// Anthropic only tells of resets to a Claude Code whose version is known.
async fn signed_in() -> (Machine, Core, ResetQuotaParams) {
    let machine = Machine::new().await;
    script(&machine.folder.path().join("bin/claude"), "echo '2.9.9 (Claude Code)'");
    let state = json!({ "oauthAccount": { "organizationUuid": "org-of-the-test" } });
    write(&machine.folder.path().join("home/.claude/.claude.json"), &state);
    let core = machine.core().await;
    core.call::<installs::Updates>(api::Refresh { refresh: true }).await;
    let account_id = core.account("claude").await.unwrap().id;
    machine.web.calls();
    (machine, core, ResetQuotaParams { account_id, confirmed: true })
}

/// What was asked of Anthropic: its own words, and what each claim brought.
fn asked(machine: &Machine) -> (Vec<String>, Vec<Value>) {
    let calls = machine.web.calls();
    let claims = calls.iter().filter(|call| call.what.contains("reset_rate_limits")).map(|call| call.body.clone());
    let claims = claims.collect();
    (calls.into_iter().map(|call| call.what).filter(|what| what.contains("/api/o")).collect(), claims)
}

#[tokio::test]
async fn claude_spends_the_one_that_is_lost_first_once_its_owner_confirms() {
    let (machine, core, params) = signed_in().await;
    let resets = [
        ("grant-later", "2099-06-01T00:00:00Z"),
        ("grant-first", "2098-06-01T00:00:00Z"),
        ("grant-over", "2020-01-01T00:00:00Z"),
    ];
    machine.web.give(USAGE, 200, plan(100.0, &resets));
    machine.web.give(CLAIM, 200, json!({ "result": "reset" }));
    let unsure = ResetQuotaParams { confirmed: false, ..params };
    let refused = core.client.call::<accounts::ResetQuota>(&unsure).await.unwrap_err();
    assert_eq!(refused.message, "quotas.reset confirmed: expected true");
    assert!(machine.web.calls().is_empty(), "nothing is asked before");

    let reset = core.call::<accounts::ResetQuota>(params).await;
    assert_eq!((reset.outcome, reset.quota.status), (ResetOutcome::Reset, QuotaStatus::Ready));
    let calls = machine.web.calls();
    let [chosen, claim, read] = &calls[..] else { panic!("{calls:?}") };
    assert!(chosen.what.starts_with("GET") && chosen.what.ends_with("/oauth/usage?cedar_ember=1&skip_spend=1"));
    assert!(read.what.starts_with("GET") && read.what.ends_with("/oauth/usage?cedar_ember=1"));
    assert_eq!((claim.what.starts_with("POST"), claim.what.ends_with(CLAIM)), (true, true), "{claim:?}");
    assert_eq!(claim.header("authorization"), "Bearer sk-of-the-test");
    assert_eq!(claim.header("user-agent"), "claude-cli/2.9.9 (external, cli)");
    let name = claim.body["request_id"].as_str().filter(|name| !name.is_empty()).unwrap();
    assert_eq!(claim.body, json!({ "program": "cedar_ember", "grant_id": "grant-first", "request_id": name }));
    let told = json!(reset).to_string();
    assert!(!told.contains("grant-") && !told.contains("sk-of-the-test"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn claude_is_asked_again_for_the_same_one_when_nobody_saw_the_end() {
    let (machine, core, params) = signed_in().await;
    machine.web.give(USAGE, 200, plan(100.0, &[("grant-first", "2098-06-01T00:00:00Z")]));
    machine.web.give(CLAIM, 500, json!({}));
    let unsure = core.client.call::<accounts::ResetQuota>(&params).await.unwrap_err();
    assert!(unsure.message.contains("could not confirm the reset request (HTTP 500)"), "{unsure:?}");
    assert_eq!(unsure.data.unwrap()["says"], "reset-unsure", "a person reads it in their language");
    let (_, first) = asked(&machine);
    core.crash().await;

    // Another one would be the first now.
    machine.web.give(USAGE, 200, plan(0.0, &[("grant-second", "2097-06-01T00:00:00Z")]));
    machine.web.give(CLAIM, 200, json!({ "result": "already_used" }));
    let core = machine.core().await;
    assert_eq!(core.call::<accounts::ResetQuota>(params).await.outcome, ResetOutcome::AlreadyRedeemed);
    let (_, again) = asked(&machine);
    assert_eq!((again.len(), &again[0]["grant_id"]), (1, &json!("grant-first")));
    assert_eq!(again, first, "the same attempt, so the same name");
    core.stop().await;
}

#[tokio::test]
async fn what_claude_answers_to_a_reset_is_what_its_owner_is_told() {
    let (machine, core, params) = signed_in().await;
    machine.web.give(USAGE, 200, plan(100.0, &[("grant-only", "2098-06-01T00:00:00Z")]));
    let answers = [("not_limited", ResetOutcome::NothingToReset), ("ineligible", ResetOutcome::NoCredit)];
    let mut names = vec![];
    for (answer, outcome) in answers {
        machine.web.give(CLAIM, 200, json!({ "result": answer }));
        assert_eq!(core.call::<accounts::ResetQuota>(params).await.outcome, outcome);
        names.extend(asked(&machine).1);
    }
    for (answer, why) in [("cooldown", "Claude resets are cooling down"), ("unheard of", "could not confirm the reset")]
    {
        machine.web.give(CLAIM, 200, json!({ "result": answer }));
        let refused = core.client.call::<accounts::ResetQuota>(&params).await.unwrap_err();
        assert!(refused.message.contains(why), "{refused:?}");
        names.extend(asked(&machine).1);
    }

    // It is made, but how much is left cannot be read: what was known stays, as old.
    machine.web.give(USAGE, 500, json!({}));
    machine.web.give(CLAIM, 200, json!({ "result": "reset" }));
    let reset = core.call::<accounts::ResetQuota>(params).await;
    assert_eq!((reset.outcome, reset.quota.status), (ResetOutcome::Reset, QuotaStatus::Unavailable));
    assert_eq!(used(&reset.quota), [("5 hours", 3.0), ("Weekly", 100.0)]);
    names.extend(asked(&machine).1);
    let names: Vec<_> = names.iter().map(|claim| claim["request_id"].as_str().unwrap()).collect();
    let [first, second, third, unsure, last] = names[..] else { panic!("{names:?}") };
    assert!(first != second && second != third && third != unsure, "each that has an end is over: {names:?}");
    assert_eq!(unsure, last, "nobody knew the end of that one");

    // That failure does not keep anybody from seeing how far the plan is after the next one.
    machine.web.give(USAGE, 200, plan(0.0, &[("grant-only", "2098-06-01T00:00:00Z")]));
    let reset = core.call::<accounts::ResetQuota>(params).await;
    assert_eq!((reset.quota.status, used(&reset.quota)[1]), (QuotaStatus::Ready, ("Weekly", 0.0)));
    core.stop().await;
}

#[tokio::test]
async fn two_that_confirm_at_once_spend_one() {
    let machine = Machine::new().await;
    let home = machine.folder.path().join("home/.codex");
    write(&home.join("limits.json"), &codex(1));
    fs::write(home.join("slow"), "").unwrap();
    let core = machine.core().await;
    let params = ResetQuotaParams { account_id: core.account("codex").await.unwrap().id, confirmed: true };
    let reset = || core.call::<accounts::ResetQuota>(params);
    let (one, other) = tokio::join!(reset(), reset());
    assert_eq!((one.outcome, other.outcome), (ResetOutcome::Reset, ResetOutcome::Reset));
    assert_eq!(fs::read_to_string(home.join("spent")).unwrap().lines().count(), 1);

    // Nothing is spent of what its owner does not want read, nor of what has none.
    let off = accounts::ConfigureQuotaParams { account_id: params.account_id, enabled: false };
    core.call::<accounts::ConfigureQuota>(off).await;
    let refused = core.client.call::<accounts::ResetQuota>(&params).await.unwrap_err();
    assert!(refused.message.contains("Enable quota monitoring"), "{refused:?}");
    let echo = ResetQuotaParams { account_id: core.account("echo").await.unwrap().id, confirmed: true };
    let refused = core.client.call::<accounts::ResetQuota>(&echo).await.unwrap_err();
    assert!(refused.message.contains("not supported"), "{refused:?}");
    assert_eq!(fs::read_to_string(home.join("spent")).unwrap().lines().count(), 1);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_does_not_answer_keeps_nobody_waiting() {
    let machine = Machine::new().await;
    script(&machine.folder.path().join("bin/codex"), "while [ ! -e \"$CODEX_HOME/go\" ]; do sleep 0.1; done");
    let mut core = machine.core().await;
    let params = accounts::QuotasParams { refresh: false, request_id: Some("page".into()) };
    let client = core.client.clone();
    let asking = client.call::<accounts::Quotas>(&params);
    tokio::pin!(asking);
    let row = tokio::select! {
        quotas = &mut asking => panic!("Codex said nothing yet: {quotas:?}"),
        told = core.hear::<accounts::QuotaProgress>(|told| told.quota.provider_id == "claude") => told.quota,
    };
    assert_eq!(row.status, QuotaStatus::Ready);
    fs::write(machine.folder.path().join("home/.codex/go"), "").unwrap();
    let quotas = asking.await.unwrap();
    assert_eq!(of(&quotas, "codex").status, QuotaStatus::Unavailable, "it ended without a word");
    assert_eq!(of(&look(&core).await, "claude").status, QuotaStatus::Ready);
    core.stop().await;
}

/// What was asked before a reset does not say how far the account is after it.
#[tokio::test]
async fn a_reset_is_followed_by_a_reading_of_its_own() {
    let machine = Machine::new().await;
    let home = machine.folder.path().join("home/.codex");
    write(&home.join("limits.json"), &codex(1));
    fs::write(home.join("hold"), "").unwrap();
    let core = machine.core().await;
    let params = ResetQuotaParams { account_id: core.account("codex").await.unwrap().id, confirmed: true };
    let resets = async {
        soon("the plan is asked for", async || home.join("held").exists()).await;
        core.call::<accounts::ResetQuota>(params).await
    };
    let goes_on = async {
        soon("it is spent", async || home.join("spent").exists()).await;
        let window = json!({ "usedPercent": 1, "windowDurationMins": 300, "resetsAt": 4_070_908_800_i64 });
        write(&home.join("limits.json"), &json!({ "rateLimits": { "primary": window } }));
        fs::remove_file(home.join("held")).unwrap();
    };
    let (_, reset, ()) = tokio::join!(look(&core), resets, goes_on);
    assert_eq!((reset.outcome, used(&reset.quota)), (ResetOutcome::Reset, vec![("5 hours", 1.0)]));
    core.stop().await;
}
