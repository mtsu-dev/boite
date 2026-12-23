//! How hard a model can think, which an agent of the protocol only says of the one it is on.

use crate::{
    core::{Core, Folder, script},
    providers::describe,
};
use api::{
    composer, council, providers,
    turns::{Finished, TurnStatus},
};
use serde_json::{Value, json};

/// It starts on `one` and says what its prompt is answered with. One that is `slow` only ends when it is told to.
const AGENT: &str = r#"
text() { rest=${line#*\"$1\":\"}; echo "${rest%%\"*}"; }
say() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
answer() { rest=${line#*\"id\":}; say "\"id\":${rest%%[,\}]*},\"result\":$1"; }
tell() { say "\"method\":\"session/update\",\"params\":{\"sessionId\":\"s\",\"update\":{\"sessionUpdate\":$1}}"; }
model=one level=low
options() {
    more=low; [ $model = two ] && more=xhigh
    models='"id":"m","category":"model","options":[{"value":"one"},{"value":"two"}]'
    levels="\"id\":\"e\",\"category\":\"thought_level\",\"options\":[{\"value\":\"low\"},{\"value\":\"$more\"}]"
    echo "\"configOptions\":[{$models,\"currentValue\":\"$model\"},{$levels,\"currentValue\":\"$level\"}]"
}
while read -r line; do
    case "$(text method)" in
        initialize) answer '{"protocolVersion":1,"agentCapabilities":{}}' ;;
        session/new) answer "{\"sessionId\":\"s\",$(options)}" ;;
        session/set_config_option)
            case "$(text configId)" in m) model=$(text value) level=low ;; e) level=$(text value) ;; esac
            answer "{$(options)}" ;;
        session/prompt)
            asked=$line
            said="\"content\":{\"type\":\"text\",\"text\":\"On $model at $level.\"}"
            tell "\"agent_message_chunk\",$said"
            case "$line" in *'slow"'*) ;; *) answer '{"stopReason":"end_turn"}' ;; esac ;;
        session/cancel) line=$asked; answer '{"stopReason":"cancelled"}' ;;
    esac
done"#;

fn describe_it(folder: &Folder, more: &Value) {
    let mut file = json!({ "protocol": "acp" });
    file.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    describe(folder, "fake", json!([{ "kind": "path", "value": "fake" }]), file);
}

async fn open() -> (Folder, Core) {
    let folder = Folder::new();
    script(&folder.path().join("bin/fake"), AGENT);
    describe_it(&folder, &json!({}));
    let core = Core::start(&folder).await;
    (folder, core)
}

/// Nobody was on the model of a member yet: its agent is asked, or it would think less than a council does.
#[tokio::test]
async fn a_member_of_a_council_thinks_as_hard_as_its_model_can() {
    let (folder, core) = open().await;
    let thread = core.thread(&folder).await.id;
    let asked = json!({ "threadId": thread, "request": "Is it good?", "models": ["fake/two", "fake/two:low"] });
    let council = core.ask::<council::Start>(asked).await;
    let seats: Vec<_> = council.members.iter().map(|it| (&*it.model, it.effort.as_deref())).collect();
    assert_eq!(seats, [("two", Some("xhigh")), ("two", Some("low"))]);
    core.stop().await;
}

/// The list was read again since it was written, by an agent that was updated and is on another model.
#[tokio::test]
async fn what_waits_leaves_at_a_level_that_nobody_knows_any_more() {
    let (folder, mut core) = open().await;
    let thread = core.thread_with(&folder, "fake").await;
    core.change(thread.id, json!({ "model": "two", "effort": "xhigh" })).await;
    let running = core.prompt(thread.id, "slow").await;
    core.writes().await;
    let queued = json!([{ "id": "next", "text": "now", "attachments": [] }]);
    let value = json!({ "input": { "text": "", "attachments": [], "queued": queued, "paused": false } });
    let put = json!({ "section": "inputs", "id": thread.id, "expectedRevision": 0, "value": value });
    assert!(core.ask::<composer::Put>(put).await.accepted);
    core.change(thread.id, json!({ "model": "one", "effort": null })).await;

    describe_it(&folder, &json!({ "shortName": "another" }));
    core.ask::<providers::Reload>(json!({})).await;
    let asked = json!({ "providerId": "fake", "accountId": thread.account_id, "refresh": true });
    let listed = core.ask::<providers::Probe>(asked).await.models.read().unwrap();
    assert!(listed.iter().find(|model| model.id == "two").unwrap().effort.is_none(), "{listed:?}");

    core.stop_turn(&running).await;
    let next = core.hear::<Finished>(|_| true).await.0;
    assert_eq!((next.status, next.error.as_deref()), (TurnStatus::Done, None));
    assert_eq!(core.last_words(thread.id).await, "On two at xhigh.");
    core.stop().await;
}
