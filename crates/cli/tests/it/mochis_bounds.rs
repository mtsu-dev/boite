//! What a mochi may not go past: how much it is told, where its files are, what may wake it.

use crate::{
    core::Folder,
    mochis::{born, count},
    team::alone,
};
use api::{
    code,
    mochis::{SetLimits, Tell},
};
use serde_json::{Value, json};

#[tokio::test]
async fn a_long_event_from_outside_is_cut_and_one_too_many_is_refused() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;
    let event = |key: usize, text: &str| json!({ "agent": "pixel", "key": key.to_string(), "text": text });
    let kept = || folder.journal().query_row("SELECT text FROM facts", [], |row| row.get::<_, String>(0)).unwrap();

    let log = "x".repeat(15_000);
    core.ask::<Tell>(event(0, &log)).await;
    assert!(kept().ends_with(&format!("speaking to you: \"{log}\"")), "one that fits is whole");
    // As data, each of its lines takes one letter more.
    core.ask::<Tell>(event(0, &"y\n".repeat(7_999))).await;
    let cut = kept();
    assert!(cut.ends_with(" of 15997 characters)") && cut.contains("(cut by Boite at 1"), "{cut}");
    assert!((15_000..=16_000).contains(&cut.len()), "{}", cut.len());
    let why = core.refused::<Tell>(event(0, &"x".repeat(16_001))).await;
    assert!(why.message.contains("text: expected 1 to 16000 characters"), "{}", why.message);

    // An hour of the clock may begin meanwhile, and then more of them are heard.
    let mut refused = vec![];
    for key in 1..125 {
        refused.extend(core.attempt::<Tell>(event(key, "Ring.")).await.err());
    }
    assert!((4..=65).contains(&refused.len()), "{}", refused.len());
    let told = count(&folder, "SELECT count(*) FROM facts");
    assert_eq!(told as usize + refused.len(), 125, "who sent one that is dropped hears that it is");
    let why = &refused[0];
    assert_eq!((why.code, &why.data.as_ref().unwrap()["field"]), (code::REFUSED, &json!("agent")));
    assert_eq!(why.message, "agents.event: Pixel received too many events this hour; this one was dropped");
    let said = core.messages(thread).await.iter().map(|message| json!(message.parts).to_string()).collect::<String>();
    assert!(said.contains("Event dropped: more than 60 arrived this hour."), "{said}");
    core.ask::<Tell>(event(0, "Ring again.")).await;
    assert_eq!(count(&folder, "SELECT count(*) FROM facts"), told, "it takes the place of another of {id}");
    core.stop().await;
}
