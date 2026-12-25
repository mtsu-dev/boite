//! Who serves the model of dsh, and what becomes of a request when one of them refuses. The agent always asks for the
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
        set.gateway.give("/v1/models", 200, rows(&[PAID, MISTRAL, ROUTE, FIRST]));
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
async fn auto_takes_the_next_plan_and_every_conversation_knows_which_one_refused() {
    if !is_fenced() {
        return;
    }
    let set = Set::of_all([]).await;
    set.gateway.refuses(FIRST, 429, Some("3600"));
    let (mut core, one) = set.begin().await;
    named(&core, &one).await;
    assert_eq!(core.answer(one.id, "do-ask").await, OVER, "its agent hears of no refusal");
    assert_eq!(set.asked(), [FIRST, ROUTE]);
    assert_eq!(core.answer(one.id, "do-ask").await, OVER);
    assert_eq!(set.asked(), [ROUTE]);
    let other = core.thread_with(&set.folder, "dsh").await;
    named(&core, &other).await;
    assert_eq!(core.answer(other.id, "do-ask").await, OVER);
    assert_eq!(set.asked(), [ROUTE], "nor asks again who refused another");

    // All of them are used up. What is paid by the token is never asked, and the one that rests is asked last.
    set.gateway.refuses(ROUTE, 429, None);
    set.gateway.refuses(MISTRAL, 429, None);
    let said = "Douane refused the DeepSeek request (OpenCode Go 429, Mistral 429, OpenDesign 429)";
    assert_eq!(core.answer(one.id, "do-ask").await, said);
    assert_eq!(set.asked(), [ROUTE, MISTRAL, FIRST]);
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_stays_with_the_source_that_answered_it() {
    if !is_fenced() {
        return;
    }
    let set = Set::of_all([]).await;
    // Its rest is over before anybody can ask again.
    set.gateway.refuses(FIRST, 503, Some("0.001"));
    let (mut core, one) = set.begin().await;
    named(&core, &one).await;
    core.answer(one.id, "do-ask").await;
    assert_eq!(set.asked(), [FIRST, ROUTE]);
    set.gateway.serves(FIRST);
    core.answer(one.id, "do-ask").await;
    assert_eq!(set.asked(), [ROUTE], "it has what was said so far");
    let other = core.thread_with(&set.folder, "dsh").await;
    named(&core, &other).await;
    core.answer(other.id, "do-ask").await;
    assert_eq!(set.asked(), [FIRST]);
    core.stop().await;
}

#[tokio::test]
async fn auto_passes_over_a_source_that_is_signed_out_and_leaves_go_once_its_plan_did_not_pay() {
    if !is_fenced() {
        return;
    }
    // Only that of Go says who pays, so only there it counts.
    let set = Set::of_all([vec![Say::Text("Paid."), Say::Unpaid], vec![Say::Text("Else."), Say::Unpaid]]).await;
    set.gateway.refuses(FIRST, 401, None);
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    let turn = core.turn(thread.id, "do-ask").await;
    assert_eq!(turn.status, TurnStatus::Error);
    assert!(why(&turn).contains("Douane did not confirm OpenCode Go billing"), "{turn:?}");
    assert_eq!(set.asked(), [FIRST, ROUTE]);
    assert_eq!(core.answer(thread.id, "do-ask").await, "Else.");
    assert_eq!(set.asked(), [MISTRAL]);
    core.stop().await;
}

#[tokio::test]
async fn a_source_that_a_person_chose_never_becomes_another_and_a_wrong_request_goes_to_nobody_else() {
    if !is_fenced() {
        return;
    }
    let set = Set::of_all([]).await;
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    core.change(thread.id, json!({ "model": MISTRAL })).await;
    set.gateway.refuses(MISTRAL, 429, None);
    assert_eq!(core.answer(thread.id, "do-ask").await, "Douane refused the DeepSeek request (Mistral 429)");
    assert_eq!(set.asked(), [MISTRAL]);

    // The conversation goes on with another one.
    core.change(thread.id, json!({ "model": ROUTE })).await;
    assert_eq!(core.answer(thread.id, "do-ask").await, OVER);
    assert_eq!(set.asked(), [ROUTE]);
    core.change(thread.id, json!({ "model": AUTO })).await;
    set.gateway.refuses(FIRST, 400, None);
    assert_eq!(core.answer(thread.id, "do-ask").await, "Douane refused the DeepSeek request (OpenDesign 400)");
    assert_eq!(set.asked(), [FIRST]);
    core.stop().await;
}

#[tokio::test]
async fn a_question_beside_a_conversation_goes_to_its_source_and_a_title_to_whoever_has_room() {
    let set = Set::of_all([]).await;
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    // Whatever becomes of its turn, which needs the fence: something was said.
    core.turn(thread.id, "hello").await;
    core.change(thread.id, json!({ "model": MISTRAL, "effort": "low" })).await;
    set.gateway.refuses(FIRST, 429, None);
    set.gateway.calls();
    assert_eq!(beside(&mut core, &thread, "question-one").await.as_deref(), Ok("aside"));
    assert_eq!(set.levels(), [(MISTRAL.into(), json!("low"))]);
    let row = core.call::<Retitle>(ThreadParams { thread_id: thread.id }).await.read().unwrap();
    assert_eq!(row.title, "aside");
    assert_eq!(set.levels(), [FIRST, ROUTE].map(|model| (model.into(), Value::Null)), "each has its own level");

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
async fn auto_goes_without_a_list_and_says_when_no_plan_has_the_model() {
    let set = Set::of_all([]).await;
    let (mut core, thread) = set.begin().await;
    named(&core, &thread).await;
    core.turn(thread.id, "hello").await;
    set.gateway.give("/v1/models", 500, json!({}));
    set.gateway.calls();
    assert_eq!(beside(&mut core, &thread, "question-one").await.as_deref(), Ok("aside"));
    assert_eq!(set.asked(), [ROUTE], "the one that there always was");
    // Nobody waits for the list to be old when it could not be read.
    set.gateway.give("/v1/models", 200, rows(&[PAID]));
    let refused = beside(&mut core, &thread, "question-two").await.unwrap_err();
    assert_eq!(refused, "dsh: Douane serves no DeepSeek subscription Auto can use: pick a source by name");
    assert!(set.asked().is_empty());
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
