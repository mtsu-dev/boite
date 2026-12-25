//! The real pi, with a model of ours behind it.

use crate::{
    core::{Core, Folder, PIXEL, tools},
    stage::{Line, Say, Stage, installed},
    titles::named,
};
use api::{
    branches::{Fork, Memory},
    messages::{Part, PartChanged, Role, ToolStatus},
    providers::{Probe, ProbeParams},
    threads::TitleSource,
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};
use std::fs;

/// The real pi in folders of its own, and the model it asks.
pub struct Set {
    pub folder: Folder,
    pub stage: Stage,
}

/// What its core is started with: pi asks nothing of the network.
pub const ALONE: (&str, &str) = ("PI_OFFLINE", "1");

impl Set {
    /// Nothing where pi is not installed: its tests have nothing to say there.
    pub async fn open(script: impl IntoIterator<Item = Line>) -> Option<Self> {
        let real = installed("pi")?;
        let (folder, stage) = (Folder::new(), Stage::open(script).await);
        folder.brings(&real);
        let model = |id: &str| {
            json!({ "id": id, "name": format!("Model {id}"), "reasoning": true, "input": ["text", "image"],
                "contextWindow": 100_000, "maxTokens": 8000 })
        };
        let stage_of = json!({ "baseUrl": format!("{}/v1", stage.url), "api": "openai-completions", "apiKey": "none",
            "models": [model("one"), model("two")] });
        let own = folder.path().join("home/.pi/agent");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("models.json"), json!({ "providers": { "stage": stage_of } }).to_string()).unwrap();
        let settings = json!({ "defaultProvider": "stage", "defaultModel": "one", "defaultThinkingLevel": "low" });
        fs::write(own.join("settings.json"), settings.to_string()).unwrap();
        Some(Self { folder, stage })
    }

    async fn core(&self) -> Core {
        let core = Core::start_with(&self.folder, [(ALONE.0, ALONE.1.into())]).await;
        core.keep_agents().await;
        core
    }

    /// The last request the model had.
    fn asked(&self) -> Value {
        self.stage.asked().pop().unwrap()
    }
}

#[tokio::test]
async fn a_turn_shows_what_pi_did_and_the_next_process_knows_it() {
    let script = [
        vec![Say::Think("Let me look."), Say::Text("I look."), Say::Call("bash", json!({ "command": "echo out" }))],
        vec![Say::Text("It says out.")],
        vec![Say::Text("Again.")],
        vec![Say::Text("Other model.")],
        vec![Say::Text("Never.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "pi").await;
    let probe = json!({ "providerId": "pi", "accountId": thread.account_id });
    let models = core.call::<Probe>(serde_json::from_value::<ProbeParams>(probe).unwrap()).await.models.read().unwrap();
    assert_eq!(models.iter().map(|model| &*model.id).collect::<Vec<_>>(), ["default", "stage/one", "stage/two"]);
    assert!(models[1].default && models[1].effort.as_ref().unwrap().levels.len() > 2, "{:?}", models[1]);

    let turn = core.prompt(thread.id, "look").await;
    let used = core.done(turn.id).await.usage.unwrap();
    assert_eq!((used.input_tokens, used.cache_read_tokens, used.output_tokens), (2000, 400, 100));
    let shown = core.parts(thread.id).await;
    let [Part::Thinking(_), Part::Text(first), Part::Tool(call), Part::Text(last)] = &shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!((&*first.text, &*last.text, call.status), ("I look.", "It says out.", ToolStatus::Done));
    assert_eq!(tools(shown.clone())[0].output.as_deref(), Some("out\n"));
    assert_eq!(core.open(thread.id).await["context"]["tokens"], 1250);
    core.stop().await;

    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    assert_eq!(core.answer(thread.id, "once more").await, "Again.");
    let asked = set.asked();
    assert!(asked.to_string().contains("It says out."), "{asked}");
    assert_eq!((&asked["model"], &asked["reasoning_effort"]), (&json!("one"), &json!("low")));
    core.change(thread.id, json!({ "model": "stage/two", "effort": "high" })).await;
    assert_eq!(core.answer(thread.id, "and you?").await, "Other model.");
    let asked = set.asked();
    assert_eq!((&asked["model"], &asked["reasoning_effort"]), (&json!("two"), &json!("high")));
    core.stop().await;
}

#[tokio::test]
async fn pi_can_be_steered_and_stopped() {
    let script = [
        vec![Say::Call("bash", json!({ "command": "sleep 1" }))],
        vec![Say::Text("Both.")],
        vec![Say::Text("I begin."), Say::Hold],
        vec![Say::Text("Here again.")],
    ];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "pi").await;
    let turn = core.prompt(thread.id, "work").await;
    core.hear::<PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    core.steer(&turn, "and this").await;
    core.done(turn.id).await;
    assert!(set.asked().to_string().contains("and this"), "{}", set.asked());

    let turn = core.prompt(thread.id, "wait").await;
    core.writes().await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    assert_eq!(core.answer(thread.id, "still there?").await, "Here again.");
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": null });
    let asked = json!({ "threadId": thread.id, "prompt": "see", "attachments": [image] });
    let turn = core.ask::<turns::Start>(asked).await;
    core.finished(turn.id).await;
    assert!(set.asked().to_string().contains("data:image/png;base64,"), "{}", set.asked());
    core.stop().await;
}

#[tokio::test]
async fn what_pi_said_names_a_conversation_and_goes_into_a_branch_of_it() {
    let script = ["Apricot noted.", "Blueberry noted.", "Cherry noted.", "Kiwi noted."];
    let Some(set) = Set::open(script.map(|text| vec![Say::Text(text)])).await else { return };
    set.stage.says_aside(r#"{"title":"Fruit to buy","needsRefinement":false,"branch":"fruit"}"#);
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "pi").await;
    let turn = core.prompt(thread.id, "Buy an apricot").await;
    let row = named(&mut core, 2).await;
    assert_eq!((&*row.title, row.title_source), ("Fruit to buy", TitleSource::Agent));
    assert_eq!(core.finished_since(&turn).await.status, TurnStatus::Done);
    assert_eq!(core.answer(thread.id, "Buy a blueberry").await, "Blueberry noted.");

    let answer = core.said_by(Role::Assistant, thread.id).await[0];
    let fork = core.ask::<Fork>(json!({ "threadId": thread.id, "messageId": answer })).await.read().unwrap();
    assert_eq!(fork.fork_origin.unwrap().mode, Memory::Native);
    core.subscribe(fork.id).await;
    let prompt = core.said_by(Role::User, thread.id).await[1];
    assert_eq!(core.answer(fork.id, "Buy a cherry").await, "Cherry noted.");
    let in_the_fork = set.asked().to_string();
    assert_eq!(core.rewind(thread.id, prompt).await.session, Memory::Native);
    assert_eq!(core.answer(thread.id, "Buy a kiwi").await, "Kiwi noted.");
    for heard in [in_the_fork, set.asked().to_string()] {
        assert!(heard.contains("Apricot noted.") && !heard.contains("lueberry"), "{heard}");
    }
    core.stop().await;
}
