//! How much of a plan is left: the programs are scripts, and the whole internet is a [`Stage`].

mod early;
mod google;
mod others;
mod resets;
mod spark;

use crate::{
    core::{Core, Folder, script, soon},
    stage::Stage,
};
use api::{
    ThreadId, Time,
    accounts::{self, Period, Quota, QuotaStatus, ResetOutcome},
    gateway, installs,
    threads::{self, Thread},
    turns::{self, Operation},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// A Codex that answers for its account, and writes down what it is asked.
const CODEX: &str = r#"
while read -r line; do
  id=$(printf %s "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *rateLimits/read*)
      limits=$(cat "$CODEX_HOME/limits.json")
      if mv "$CODEX_HOME/hold" "$CODEX_HOME/held" 2> /dev/null; then
        while [ -e "$CODEX_HOME/held" ]; do sleep 0.05; done
      fi
      echo "{\"id\":$id,\"result\":$limits}" ;;
    *account/read*)
      if [ -e "$CODEX_HOME/who.json" ]; then echo "{\"id\":$id,\"result\":$(cat "$CODEX_HOME/who.json")}"; fi ;;
    *consume*)
      echo "$line" >> "$CODEX_HOME/spent"
      if [ -e "$CODEX_HOME/slow" ]; then sleep 0.5; fi
      if [ -e "$CODEX_HOME/broken" ]; then rm "$CODEX_HOME/broken"; exit 1; fi
      echo "{\"id\":$id,\"result\":{\"outcome\":\"reset\"}}" ;;
    *initialize\"*) echo "{\"id\":$id,\"result\":{}}" ;;
  esac
done"#;

/// A machine where Claude Code and Codex are signed in.
struct Machine {
    folder: Folder,
    web: Stage,
}

impl Machine {
    async fn new() -> Self {
        let (folder, web) = (Folder::new(), Stage::open([]).await);
        let home = folder.path().join("home");
        script(&folder.path().join("bin/claude"), "exit 1");
        script(&folder.path().join("bin/codex"), CODEX);
        write(
            &home.join(".claude/.credentials.json"),
            &json!({ "claudeAiOauth": { "accessToken": "sk-of-the-test" } }),
        );
        write(&home.join(".codex/auth.json"), &json!({}));
        write(&home.join(".codex/limits.json"), &codex(0));
        web.give("/api/oauth/usage", 200, claude(12.0));
        Self { folder, web }
    }

    async fn core(&self) -> Core {
        let at = |inside: &str| self.folder.path().join(inside).to_string_lossy().into_owned();
        let env = [
            ("HOME", at("home")),
            ("CLAUDE_CONFIG_DIR", at("home/.claude")),
            ("CODEX_HOME", at("home/.codex")),
            ("BOITE_WEB", self.web.url.trim_start_matches("http://").into()),
        ];
        Core::start_with(&self.folder, env).await
    }

    /// Whoever was asked was asked long ago.
    fn age(&self) {
        let sql = "UPDATE documents SET data = json_set(data, '$.asked', 1) WHERE data ->> '$.asked' IS NOT NULL";
        assert!(self.folder.journal().execute(sql, []).unwrap() > 0);
    }

    /// The time to look for the alerts comes. A timer that is set wakes the others.
    async fn is_time(&self, core: &Core) {
        self.age();
        self.folder.journal().execute("UPDATE timers SET at = 1 WHERE what = '\"Limits\"'", []).unwrap();
        let thread = core.thread(&self.folder).await;
        core.ask::<threads::Snooze>(json!({ "threadId": thread.id, "until": Time::now().0 + 3_600_000 })).await;
    }

    fn asked(&self, path: &str) -> usize {
        self.web.calls().iter().filter(|call| call.what.contains(path)).count()
    }
}

fn write(file: &Path, what: &Value) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, what.to_string()).unwrap();
}

fn claude(used: f64) -> Value {
    json!({
        "five_hour": { "utilization": 3, "resets_at": "2098-12-22T10:00:00.250Z" },
        "seven_day": { "utilization": used, "resets_at": "2099-01-01T00:00:00+00:00" },
    })
}

fn codex(resets: u32) -> Value {
    let credit = json!({ "id": "credit-1", "status": "available", "resetType": "codexRateLimits", "expiresAt": 4_070_908_800_i64 });
    json!({
        "rateLimits": { "primary": { "usedPercent": 100, "windowDurationMins": 300, "resetsAt": 4_070_908_800_i64 },
            "secondary": { "usedPercent": 60, "windowDurationMins": 10080, "resetsAt": 4_070_908_800_i64 } },
        "rateLimitResetCredits": { "availableCount": resets, "credits": if resets > 0 { vec![credit] } else { vec![] } },
    })
}

async fn look(core: &Core) -> Vec<Quota> {
    core.call::<accounts::Quotas>(accounts::QuotasParams::default()).await
}

fn of<'a>(quotas: &'a [Quota], provider: &str) -> &'a Quota {
    quotas.iter().find(|quota| quota.provider_id == provider).unwrap()
}

fn used(quota: &Quota) -> Vec<(&str, f64)> {
    quota.limits.windows.iter().map(|window| (&*window.label, window.used_percent)).collect()
}

#[tokio::test]
async fn a_plan_is_read_when_someone_looks_and_no_more_often() {
    let machine = Machine::new().await;
    let mut core = machine.core().await;
    let params = accounts::QuotasParams { refresh: false, request_id: Some("page".into()) };
    let quotas = core.call::<accounts::Quotas>(params).await;
    let (claude_row, codex_row) = (of(&quotas, "claude"), of(&quotas, "codex"));
    assert_eq!((claude_row.status, used(claude_row)), (QuotaStatus::Ready, vec![("5 hours", 3.0), ("Weekly", 12.0)]));
    assert_eq!(claude_row.limits.windows[1].resets_at, Some(Time(4_070_908_800_000)));
    assert_eq!((codex_row.status, used(codex_row)), (QuotaStatus::Ready, vec![("5 hours", 100.0), ("Weekly", 60.0)]));
    let progress = core.hear::<accounts::QuotaProgress>(|told| told.quota.provider_id == "claude").await;
    assert_eq!((&*progress.request_id, progress.quota.status), ("page", QuotaStatus::Ready));
    let call = machine.web.calls().into_iter().find(|call| call.what.contains("usage")).unwrap();
    assert_eq!(call.header("authorization"), "Bearer sk-of-the-test");

    let again = accounts::QuotasParams { refresh: true, request_id: None };
    core.call::<accounts::Quotas>(again).await;
    assert_eq!(machine.asked("usage"), 0, "it was asked a moment ago");
    core.stop().await;

    // It fails: what was known is shown, as old, and it is left alone for a while.
    machine.age();
    machine.web.give("/api/oauth/usage", 429, json!({}));
    let core = machine.core().await;
    for _ in 0..2 {
        let quotas = look(&core).await;
        let row = of(&quotas, "claude");
        assert_eq!((row.status, used(row).len()), (QuotaStatus::Unavailable, 2));
        assert!(row.error.as_ref().unwrap().contains("rate limited"), "{row:?}");
    }
    assert_eq!(machine.asked("usage"), 1);

    let off = accounts::ConfigureQuotaParams { account_id: core.account("claude").await.unwrap().id, enabled: false };
    let quotas = core.call::<accounts::ConfigureQuota>(off).await;
    let row = of(&quotas, "claude");
    assert_eq!((row.status, row.enabled, used(row).len()), (QuotaStatus::Disabled, false, 0));
    let silent = &quotas.iter().find(|row| row.status == QuotaStatus::Unsupported).unwrap().provider_id;
    let off = accounts::ConfigureQuotaParams { account_id: core.account(silent).await.unwrap().id, enabled: false };
    let quotas = core.call::<accounts::ConfigureQuota>(off).await;
    let row = of(&quotas, silent);
    assert_eq!((row.status, row.enabled), (QuotaStatus::Unsupported, false), "{silent} never tells");
    look(&core).await;
    assert_eq!(machine.asked("usage"), 0, "nobody wants to know");
    core.stop().await;
}

#[tokio::test]
async fn anthropic_is_told_which_claude_code_is_here() {
    let machine = Machine::new().await;
    script(&machine.folder.path().join("bin/claude"), "echo '2.9.9 (Claude Code)'");
    let named = || {
        let calls = machine.web.calls();
        calls.iter().find(|call| call.what.contains("usage")).unwrap().header("user-agent").to_string()
    };
    let core = machine.core().await;
    look(&core).await;
    assert_eq!(named(), "Boite", "nobody asked the program yet");
    core.call::<installs::Updates>(api::Refresh { refresh: true }).await;
    core.stop().await;

    machine.age();
    let core = machine.core().await;
    look(&core).await;
    assert_eq!(named(), "claude-cli/2.9.9 (external, cli)");
    core.stop().await;
}

#[tokio::test]
async fn a_reset_is_spent_once() {
    let machine = Machine::new().await;
    let home = machine.folder.path().join("home/.codex");
    let core = machine.core().await;
    let params = accounts::ResetQuotaParams { account_id: core.account("codex").await.unwrap().id, confirmed: true };
    assert_eq!(core.call::<accounts::ResetQuota>(params).await.outcome, ResetOutcome::NoCredit);

    write(&home.join("limits.json"), &codex(1));
    fs::write(home.join("broken"), "").unwrap();
    assert!(core.client.call::<accounts::ResetQuota>(&params).await.is_err(), "it ended before it answered");
    let reset = core.call::<accounts::ResetQuota>(params).await;
    assert_eq!((reset.outcome, reset.quota.status), (ResetOutcome::Reset, QuotaStatus::Ready));
    let spent = fs::read_to_string(home.join("spent")).unwrap();
    let spent: Vec<Value> =
        spent.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["params"].take()).collect();
    assert_eq!((spent.len(), &spent[0]["creditId"]), (2, &json!("credit-1")));
    assert_eq!(spent[0], spent[1], "the same attempt, so the same name");
    core.stop().await;
}

#[tokio::test]
async fn an_account_of_the_gateway_tells_when_it_is_nearly_used_up() {
    let machine = Machine::new().await;
    let image = "data:image/svg+xml;base64,PHN2Zy8+";
    let pools = |used: f64| {
        json!({ "updated_at": "2026-12-22T00:00:00Z", "providers": [{ "provider": "claude", "name": "Team plan", "display": "accounts", "logo": { "dark": image },
            "entries": [{ "id": "a", "label": "me@example.com · Work", "plan": "max", "accounts": 1, "status": "ready", "error": null,
                "updated_at": "2026-12-22T00:00:00Z", "credits": [],
                "windows": [{ "id": "seven_day", "label": "Weekly", "used_percent": used, "reset_at": "2099-01-01T00:00:00Z", "primary": true }] }] }] })
    };
    machine.web.give("/v1/quotas", 200, pools(40.0));
    let mut core = machine.core().await;
    let proxy = json!({ "enabled": true, "kind": "douane", "baseUrl": "http://gateway.example/v1", "dashboardUrl": "http://gateway.example" });
    let params = json!({ "subscriptionProxy": proxy, "key": "key-of-the-test" });
    core.ask::<gateway::Configure>(params).await;
    let quotas = look(&core).await;
    let [row] = &quotas[..] else { panic!("{quotas:?}") };
    assert_eq!((&*row.account_id, used(row)), ("proxy:claude:a", vec![("Weekly", 40.0)]));
    assert_eq!(machine.asked("oauth"), 0, "the gateway answers for the accounts of this machine");
    // It says how it is called and what it looks like. The image comes apart from the list.
    let version = row.gateway.as_ref().unwrap().logo.clone().unwrap();
    assert_eq!(row.provider_name, "Team plan");
    let logo = gateway::LogoParams { version };
    let drawn = core.client.call::<gateway::Logo>(&logo).await.unwrap();
    assert_eq!(drawn, gateway::LogoImage { dark: image.into(), light: None });

    let alert = |thresholds| accounts::SetAlertParams {
        account_id: row.account_id.clone(),
        period: Period::Weekly,
        thresholds,
    };
    let wrong = core.client.call::<accounts::SetAlert>(&alert(vec![20, 100])).await.unwrap_err();
    let refused = "quotas.alert.thresholds must be a list of at most 6 whole percentages left, from 0 to 99";
    assert_eq!(wrong.message, refused);
    for account_id in ["proxy:claude:z".into(), core.account("claude").await.unwrap().id.to_string()] {
        let nowhere = accounts::SetAlertParams { account_id, ..alert(vec![20]) };
        let refused = core.client.call::<accounts::SetAlert>(&nowhere).await.unwrap_err();
        let data = json!({ "field": "accountId", "expected": "an accountId quotas.list returns" });
        assert_eq!(refused.data, Some(data), "{refused:?}");
    }
    let quotas = core.call::<accounts::SetAlert>(alert(vec![20, 70])).await;
    assert_eq!(quotas[0].alerts, Some([(Period::Weekly, vec![70, 20])].into()));

    // Nobody looks: the core does, for as long as somebody wants to hear of it.
    machine.web.give("/v1/quotas", 200, pools(85.5));
    machine.is_time(&core).await;
    let told = core.hear::<accounts::QuotaAlert>(|_| true).await;
    assert_eq!((&*told.account_id, told.threshold, told.window.used_percent), ("proxy:claude:a", 20, 85.5));
    core.stop().await;

    // Another key is another gateway, as far as anybody knows.
    let core = machine.core().await;
    machine.web.give("/v1/quotas", 404, json!({}));
    let params = json!({ "subscriptionProxy": proxy, "key": "another-key" });
    core.ask::<gateway::Configure>(params).await;
    assert!(look(&core).await.is_empty());
    let pools = core.call::<gateway::Quotas>(api::Refresh::default()).await;
    assert_eq!(pools.status, gateway::PoolStatus::Unsupported);
    let refused = core.client.call::<gateway::Logo>(&logo).await.unwrap_err();
    assert_eq!(refused.data.unwrap()["field"], "version", "it went with the gateway that had it");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_held_by_a_limit_goes_on_where_there_is_room() {
    let machine = Machine::new().await;
    let mut core = machine.core().await;
    let thread = core.thread(&machine.folder).await;
    core.turn(thread.id, "/limit 0").await;
    let held = |thread: &Thread| thread.retry.is_none() && thread.recovery.is_some();
    let row = core.hear::<threads::Updated>(|told| held(&told.0.read().unwrap())).await.0.read().unwrap();
    assert_eq!(row.recovery.unwrap().detail, None, "nobody knows when, and nobody chose anything");

    let claude_account = core.account("claude").await.unwrap().id;
    let model = |id: &str| json!({ "id": id, "name": id });
    let listed = json!({ "catalog": { "models": [model("sonnet"), model("opus")], "probedAt": Time::now() } });
    let sql = "INSERT INTO documents (id, data) VALUES ('models/' || ?1, ?2) ON CONFLICT DO UPDATE SET data = ?2";
    machine.folder.journal().execute(sql, [claude_account.to_string(), listed.to_string()]).unwrap();
    let preview = threads::SwitchParams { thread_id: thread.id, account_id: claude_account };
    assert_eq!(core.call::<threads::PreviewAccountSwitch>(preview).await.session, threads::AfterSwitch::Fresh);
    let change = |what: Value| {
        let mut params = json!({ "threadId": thread.id });
        params.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
        serde_json::from_value::<threads::UpdateParams>(params).unwrap()
    };
    machine.web.give("/api/oauth/usage", 200, claude(100.0));
    core.call::<threads::Update>(change(json!({ "accountId": claude_account }))).await;
    let is_planned =
        |told: &threads::Updated| told.0.read().unwrap().retry.is_some_and(|retry| retry.resets_at.is_some());
    let retry = core.hear::<threads::Updated>(is_planned).await.0.read().unwrap().retry.unwrap();
    assert_eq!(retry.resets_at, Some(Time(4_070_908_800_000)), "it waits for the plan of the other account");

    machine.web.give("/api/oauth/usage", 500, json!({}));
    core.call::<threads::Update>(change(json!({ "model": "sonnet" }))).await;
    let row = core.hear::<threads::Updated>(|told| held(&told.0.read().unwrap())).await.0.read().unwrap();
    assert!(row.recovery.unwrap().detail.unwrap().contains("no confirmed quota"));

    // The provider failed a moment ago, and is left alone until then.
    machine.age();
    machine.web.give("/api/oauth/usage", 200, claude(50.0));
    core.call::<threads::Update>(change(json!({ "model": "opus" }))).await;
    let goes_on = |told: &turns::Started| told.0.execution.operation == Some(Operation::Resume);
    let turn = core.hear::<turns::Started>(goes_on).await.0;
    assert_eq!((&*turn.execution.provider_id, turn.execution.model.as_deref()), ("claude", Some("opus")));
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_waits_for_its_plan_is_left_as_it_is() {
    let machine = Machine::new().await;
    let mut core = machine.core().await;
    let other = core.account("claude").await.unwrap().id;
    let change = async |core: &Core, thread: ThreadId, what: Value| {
        let mut params = json!({ "threadId": thread });
        params.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
        core.ask::<threads::Update>(params).await;
        core.row(thread).await
    };

    // What it may do says nothing of who pays.
    let waits = core.thread(&machine.folder).await.id;
    core.turn(waits, "/limit 600000").await;
    let planned = core.row(waits).await.retry.unwrap();
    let row = change(&core, waits, json!({ "permissionMode": "bypassPermissions" })).await;
    assert_eq!(row.retry, Some(planned));

    // Whoever gave it up, or stopped it, goes on with it themselves.
    assert!(core.ask::<turns::CancelRetry>(json!({ "threadId": waits })).await.cancelled);
    let stopped = core.thread(&machine.folder).await.id;
    core.turn(stopped, "/limit 0").await;
    soon("nobody knows when", async || core.row(stopped).await.retry.is_none()).await;
    core.ask::<turns::Stop>(json!({ "threadId": stopped })).await;
    machine.web.give("/api/oauth/usage", 200, claude(50.0));
    for thread in [waits, stopped] {
        let row = change(&core, thread, json!({ "accountId": other })).await;
        assert_eq!(row.retry, None, "{thread}");
        assert!(row.recovery.is_some(), "{thread}");
    }
    core.stop().await;
}
