//! Who serves the model of dsh, and what its agent hears when that one refuses. The agent always asks for the
//! same model, and the core writes which one answers.

use super::{AUTO, MISTRAL, PROGRAM, ROUTE, Set, is_fenced, rows, why};
use crate::{
    core::Core,
    stage::{Line, Say},
};
use api::{
    asides::{AsideAnswered, AskAside, AskAsideParams},
    threads::{Retitle, Thread, ThreadParams},
    turns::TurnStatus,
};
use serde_json::{Value, json};

const FIRST: &str = "opendesign/deepseek-v4.1-flash";
/// It is paid by the token.
const PAID: &str = "openrouter/deepseek/deepseek-v4.1-flash";
/// What the model says when a test wrote nothing for it.
const OVER: &str = "The script is over.";

impl Set {
    /// The gateway has all of them, and the small program of ours is there.
    async fn of_all(script: impl IntoIterator<Item = Line>) -> Self {
        let set = Self::open(script).await;
        set.gateway.give("/v1/models", 200, rows(&[PAID, MISTRAL, ROUTE, FIRST, AUTO]));
        set.write(PROGRAM);
        set
    }

    /// The models that were asked since the last time, each with its level.
    fn levels(&self) -> Vec<(String, Value)> {
        let calls = self.gateway.calls().into_iter().filter(|call| call.what == "POST /v1/chat/completions");
        calls.map(|call| (call.body["model"].as_str().unwrap().into(), call.body["reasoning_effort"].clone())).collect()
    }

    fn asked(&self) -> Vec<String> {
        self.levels().into_iter().map(|(model, _)| model).collect()
    }
}

/// Nobody asks a model for the name of a conversation that has one.
async fn named(core: &Core, thread: &Thread) {
    core.change(thread.id, json!({ "title": "Mine" })).await;
}

async fn beside(core: &mut Core, thread: &Thread, request: &str) -> Result<String, String> {
    let about = AskAsideParams { thread_id: thread.id, question: "and?".into(), request_id: request.into() };
    core.call::<AskAside>(about).await;
    let answered = core.hear::<AsideAnswered>(|answered| answered.request_id == request).await;
    answered.answer.ok_or(answered.error.unwrap_or_default())
}

#[tokio::test]
async fn auto_is_one_request_to_douane_which_says_who_answered() {
    if !is_fenced() {
        return;
    }
    // Only Go says who pays, so only there it counts.
    let script = [Say::Text("Else."), Say::Text("Paid.")].map(|said| vec![said, Say::Unpaid]);
    let set = Set::of_all(script).await;
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    core.change(thread.id, json!({ "model": AUTO })).await;
    set.gateway.sends(AUTO, MISTRAL);
    assert_eq!(core.answer(thread.id, "do-ask").await, "Else.");
    set.gateway.sends(AUTO, ROUTE);
    let turn = core.turn(thread.id, "do-ask").await;
    assert_eq!(turn.status, TurnStatus::Error);
    assert!(why(&turn).contains("Douane did not confirm OpenCode Go billing"), "{turn:?}");
    assert_eq!(set.asked(), [AUTO, AUTO]);

    for (status, model, said) in [
        (503, AUTO, "Douane refused the DeepSeek request (Auto 503)"),
        (404, AUTO, "Douane refused the DeepSeek request (Auto 404)"),
        (429, AUTO, "Douane refused the DeepSeek request (Auto 429)"),
        (503, MISTRAL, "Douane refused the DeepSeek request (Mistral 503)"),
    ] {
        core.change(thread.id, json!({ "model": model })).await;
        set.gateway.refuses(model, status);
        assert_eq!(core.answer(thread.id, "do-ask").await, said);
        assert_eq!(set.asked(), [model], "nobody else is asked");
    }
    core.stop().await;
}

#[tokio::test]
async fn a_source_that_a_person_chose_never_becomes_another() {
    if !is_fenced() {
        return;
    }
    let set = Set::of_all([]).await;
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    core.change(thread.id, json!({ "model": MISTRAL })).await;
    set.gateway.refuses(MISTRAL, 429);
    assert_eq!(core.answer(thread.id, "do-ask").await, "Douane refused the DeepSeek request (Mistral 429)");
    assert_eq!(set.asked(), [MISTRAL]);

    // The conversation goes on with another one.
    core.change(thread.id, json!({ "model": ROUTE })).await;
    assert_eq!(core.answer(thread.id, "do-ask").await, OVER);
    assert_eq!(set.asked(), [ROUTE]);
    core.stop().await;
}

#[tokio::test]
async fn a_question_beside_a_conversation_goes_to_its_source_and_a_title_to_auto() {
    let set = Set::of_all([]).await;
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    // Whatever becomes of its turn, which needs the fence: something was said.
    core.turn(thread.id, "hello").await;
    core.change(thread.id, json!({ "model": MISTRAL, "effort": "low" })).await;
    set.gateway.calls();
    assert_eq!(beside(&mut core, &thread, "question-one").await.as_deref(), Ok("aside"));
    assert_eq!(set.levels(), [(MISTRAL.into(), json!("low"))]);
    let row = core.call::<Retitle>(ThreadParams { thread_id: thread.id }).await.read().unwrap();
    assert_eq!(row.title, "aside");
    assert_eq!(set.levels(), [(AUTO.into(), Value::Null)], "it has its own level");

    // An answer that does not say who paid for it.
    let answer = json!({ "choices": [{ "message": { "content": "from somebody" } }] });
    set.gateway.give("POST /v1/chat/completions", 200, answer);
    assert_eq!(beside(&mut core, &thread, "question-two").await.as_deref(), Ok("from somebody"));
    core.change(thread.id, json!({ "model": ROUTE })).await;
    let refused = beside(&mut core, &thread, "question-three").await.unwrap_err();
    assert_eq!(refused, "dsh: Douane did not confirm OpenCode Go billing");
    core.stop().await;
}

#[tokio::test]
async fn without_auto_a_conversation_starts_on_a_plan_that_is_there() {
    let set = Set::of_all([]).await;
    set.gateway.give("/v1/models", 200, rows(&[PAID, MISTRAL, ROUTE, FIRST]));
    let (mut core, before) = set.begin().await;
    assert_eq!(before.model.as_deref(), Some(ROUTE), "nobody read the list yet");
    core.change(before.id, json!({ "model": MISTRAL })).await;
    let thread = core.thread_with(&set.folder, "dsh").await;
    assert_eq!(thread.model.as_deref(), Some(FIRST));
    named(&core, &thread).await;
    core.turn(thread.id, "hello").await;
    let refused = core.refused::<api::threads::Update>(json!({ "threadId": thread.id, "model": AUTO })).await.message;
    assert_eq!(refused, format!("model: DeepSeek Harness does not offer {AUTO}."));
    set.gateway.calls();
    assert_eq!(beside(&mut core, &thread, "question-one").await.as_deref(), Ok("aside"));
    core.call::<Retitle>(ThreadParams { thread_id: thread.id }).await;
    assert_eq!(set.asked(), [FIRST, FIRST]);
    core.stop().await;
}

#[tokio::test]
async fn a_source_is_one_that_the_gateway_lists_whether_or_not_somebody_looked() {
    let set = Set::of_all([]).await;
    let (core, thread) = set.begin().await;
    let changed = core.change(thread.id, json!({ "model": MISTRAL, "effort": "high" })).await;
    assert_eq!((changed.model.as_deref(), changed.effort.as_deref()), (Some(MISTRAL), Some("high")));
    let unknown = json!({ "threadId": thread.id, "model": "nexus/deepseek-v4.1-flash" });
    let refused = core.refused::<api::threads::Update>(unknown).await.message;
    assert_eq!(refused, "model: DeepSeek Harness does not offer nexus/deepseek-v4.1-flash.");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_held_by_a_limit_goes_on_with_an_auto() {
    if !is_fenced() {
        return;
    }
    let set = Set::of_all([vec![Say::Text("From Douane.")]]).await;
    let mut listed = rows(&[ROUTE]);
    listed["data"].as_array_mut().unwrap().push(json!({ "id": "auto/mine", "name": "Mine" }));
    set.gateway.give("/v1/models", 200, listed);
    let mut core = set.core().await;
    set.lead(&core, true).await;
    let thread = core.thread(&set.folder).await;
    named(&core, &thread).await;
    core.turn(thread.id, "/limit 0").await;
    let is_held = |thread: &Thread| thread.retry.is_none() && thread.recovery.is_some();
    core.hear::<api::threads::Updated>(|told| is_held(&told.0.read().unwrap())).await;
    let account = core.account("dsh").await.unwrap().id;
    core.change(thread.id, json!({ "accountId": account, "model": "auto/mine" })).await;
    let goes_on = |told: &api::turns::Started| told.0.execution.operation == Some(api::turns::Operation::Resume);
    let turn = core.hear::<api::turns::Started>(goes_on).await.0;
    assert_eq!(turn.execution.model.as_deref(), Some("auto/mine"));
    core.stop().await;
}
