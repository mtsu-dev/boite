//! The model of Codex that has a limit of its own.

use super::{Machine, codex, write};
use crate::core::{Core, script};
use api::{
    Time,
    threads::{Thread, Updated},
    turns::{Operation, Started, TurnStatus},
};
use serde_json::{Value, json};
use std::fs;

const SPARK: &str = "gpt-6-codex-spark";

/// A Codex whose settings name that model. Its plan is used up until the test says that it is not.
const CODEX: &str = r#"
while read -r line; do
  id=${line#*'"id":'}
  id=${id%%[,\}]*}
  said='{}'
  case "$line" in
    *'"account/rateLimits/read"'*) said=$(cat "$CODEX_HOME/limits.json") ;;
    *'"model/list"'*) said='{"data":[{"id":"gpt-6"},{"id":"gpt-6-codex-spark"}]}' ;;
    *'"thread/start"'*|*'"thread/resume"'*) said='{"thread":{"id":"t"},"model":"gpt-6-codex-spark"}' ;;
    *'"turn/start"'*)
      echo "{\"id\":$id,\"result\":{\"turn\":{\"id\":\"u\"}}}"
      how='"status":"failed","error":{"message":"no","codexErrorInfo":"usageLimitExceeded"}'
      [ -e "$CODEX_HOME/pays" ] && how='"status":"completed"'
      echo "{\"method\":\"turn/completed\",\"params\":{\"threadId\":\"t\",\"turn\":{\"id\":\"u\",$how}}}"
      continue ;;
  esac
  case "$line" in *'"id":'*) echo "{\"id\":$id,\"result\":$said}" ;; esac
done"#;

/// The limits of the account, and those of that model, each used up or not.
fn limits(plan: u32, spark: u32) -> Value {
    let mut said = codex(0);
    let of = |used: u32, resets: i64| json!({ "usedPercent": used, "windowDurationMins": 300, "resetsAt": resets });
    said["rateLimitsByLimitId"] = json!({
        "codex": { "limitId": "codex", "primary": of(plan, 4_070_908_800) },
        "codex_bengalfox": { "limitId": "codex_bengalfox", "limitName": SPARK, "primary": of(spark, 4_070_995_200) },
    });
    said
}

async fn open(plan: u32, spark: u32) -> (Machine, Core, Thread) {
    let machine = Machine::new().await;
    script(&machine.folder.path().join("bin/codex"), CODEX);
    write(&machine.folder.home().join(".codex/limits.json"), &limits(plan, spark));
    let core = machine.core().await;
    let thread = core.thread_with(&machine.folder, "codex").await;
    (machine, core, thread)
}

fn waits_until(told: &Updated) -> Option<Time> {
    told.0.read().unwrap().retry?.resets_at
}

#[tokio::test]
async fn codex_left_to_its_own_model_waits_for_the_limit_of_that_one() {
    let (_machine, mut core, thread) = open(5, 100).await;
    assert_eq!(core.turn(thread.id, "work").await.status, TurnStatus::Error);
    let until = waits_until(&core.hear::<Updated>(|told| waits_until(told).is_some()).await);
    assert_eq!(until, Some(Time(4_070_995_200_000)), "the account has room, and that model has none");
    core.stop().await;
}

#[tokio::test]
async fn codex_goes_on_with_a_model_whose_own_limit_has_room() {
    let (machine, mut core, thread) = open(100, 5).await;
    let gpt = core.change(thread.id, json!({ "model": "gpt-6" })).await;
    core.turn(gpt.id, "work").await;
    let until = waits_until(&core.hear::<Updated>(|told| waits_until(told).is_some()).await);
    assert_eq!(until, Some(Time(4_070_908_800_000)));
    fs::write(machine.folder.home().join(".codex/pays"), "").unwrap();
    core.change(thread.id, json!({ "model": SPARK })).await;
    let goes_on = |told: &Started| told.0.execution.operation == Some(Operation::Resume);
    let turn = core.hear::<Started>(goes_on).await.0;
    assert_eq!(turn.execution.model.as_deref(), Some(SPARK), "it does not wait for the account");
    core.stop().await;
}
