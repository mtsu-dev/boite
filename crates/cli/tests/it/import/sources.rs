//! DeepSeek Harness had one model there. Its conversations go on with it, and can take another source from now on.

use super::{Before, text};
use crate::{
    core::soon,
    dsh::{MISTRAL, ROUTE, Set, rows},
};
use api::asides::{AsideAnswered, AskAside, AskAsideParams};
use serde_json::json;

#[tokio::test]
async fn a_conversation_with_the_only_model_there_was_goes_on_with_it() {
    let set = Set::open([]).await;
    set.write("exit 1");
    let before = Before::new(&set.folder);
    let sql = "INSERT INTO accounts VALUES ('acc_00000000000000000002', 'dsh', 'Default', NULL, 'ok', NULL, 1)";
    before.db.execute(sql, []).unwrap();
    // The list that the other core read last has that one alone.
    let list = json!({ "models": [{ "id": ROUTE, "name": "DeepSeek V4.1 Flash", "default": true }], "probedAt": 1 });
    before.keep(r#"model-catalog:["dsh","acc_00000000000000000002"]"#, &list);
    let is_of = "provider_id = 'dsh', account_id = 'acc_00000000000000000002', status = 'idle'";
    let (chosen, unsaid) = (before.thread(1, 1), before.thread(2, 2));
    before.set(chosen, &format!("{is_of}, model = '{ROUTE}', effort = 'max'"));
    before.set(unsaid, is_of);
    for (thread, number) in [(chosen, 1), (unsaid, 2)] {
        before.say(thread, number, "user", &text("What is it?"));
    }

    let mut core = set.core_as(&["--import", &before.folder.to_string_lossy()]).await;
    soon("both come in", async || core.threads().await.len() == 2).await;
    set.lead(&core, true).await;
    set.gateway.give("/v1/models", 200, rows(&[ROUTE, MISTRAL, "opendesign/deepseek-v4.1-flash"]));
    assert_eq!(core.row(chosen).await.model.as_deref(), Some(ROUTE));
    set.gateway.calls();
    let mut asked = vec![];
    for (thread, request) in [(chosen, "question-one"), (unsaid, "question-two")] {
        core.subscribe(thread).await;
        let about = AskAsideParams { thread_id: thread, question: "and?".into(), request_id: request.into() };
        core.call::<AskAside>(about).await;
        let answered = core.hear::<AsideAnswered>(|answered| answered.thread_id == thread).await;
        assert_eq!(answered.answer.as_deref(), Some("aside"), "{answered:?}");
        let calls = set.gateway.calls().into_iter().filter(|call| call.what == "POST /v1/chat/completions");
        asked.extend(calls.map(|call| call.body["model"].clone()));
    }
    // Where nobody chose a model, any plan with room does.
    assert_eq!(asked, [ROUTE, "opendesign/deepseek-v4.1-flash"]);
    core.change(chosen, json!({ "effort": "low" })).await;
    let row = core.change(chosen, json!({ "model": MISTRAL })).await;
    assert_eq!(row.model.as_deref(), Some(MISTRAL));
    core.stop().await;
}
