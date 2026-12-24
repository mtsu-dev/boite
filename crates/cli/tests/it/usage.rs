use crate::{
    core::{Core, Folder, soon},
    devices::paired,
    internet::Internet,
};
use api::{
    Empty, Time,
    logs::{Query, Read},
    messages::Role,
    projects,
    threads::{AboutParams, Remove, ThreadParams},
    trash,
    turns::Usage,
    usage::{Detail, History, HistoryParams, OfThread, Origin, Past, Totals},
};
use serde_json::{Map, Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{Duration, timeout},
};

/// Gives the next request to the internet this list of models, and says what was asked.
async fn serve(internet: &TcpListener, list: &str) -> String {
    let (mut stream, _) = timeout(Duration::from_secs(20), internet.accept()).await.expect("it is asked").unwrap();
    let mut asked = vec![];
    while !asked.ends_with(b"\r\n\r\n") {
        stream.read_buf(&mut asked).await.unwrap();
    }
    let head = format!("HTTP/1.1 200 OK\r\nETag: \"first\"\r\nContent-Length: {}\r\n\r\n", list.len());
    stream.write_all((head + list).as_bytes()).await.unwrap();
    String::from_utf8(asked).unwrap()
}

async fn past(core: &Core) -> Past {
    let edges = vec![Time(0), Time::now(), Time(Time::now().0 + 86_400_000)];
    core.call::<History>(HistoryParams { edges, provider_id: None, project_id: None }).await
}

#[tokio::test]
async fn what_was_spent_is_known_even_of_what_is_gone() {
    let folder = Folder::new();
    let internet = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = || [("BOITE_WEB", internet.local_addr().unwrap().to_string())];
    folder.offers("maker", &["brand-new-1-20261201"]);
    let mut core = Core::start_with(&folder, web()).await;
    let id = core.thread_with(&folder, "maker").await.id;
    let turn = core.turn(id, "one two three").await;
    let used = turn.usage.expect("the agent says what it used");
    // A sum has no word for how the numbers of a turn are to be read.
    let used = Usage { buckets: None, ..used };
    assert_eq!((used.input_tokens, used.cost_usd_equivalent), (3, None));

    // No build knows this model. Whoever sells it does, and nobody waits for the answer.
    let unknown = past(&core).await;
    assert_eq!(
        (unknown.rows.len(), unknown.rows[0].price.as_ref(), unknown.pricing.origin),
        (1, None, Origin::Bundled)
    );
    let model = |release: &str, output: &str| json!({ "release_date": release, "modalities": { "output": [output] }, "cost": { "input": 1000, "output": 2000 } });
    let models = json!({ "Brand-New-1": model("2026-12-01", "text"), "old": model("2024-12-01", "text"),
        "painter": model("2026-12-01", "image"), "open-70b": model("2026-12-01", "text") });
    // A list without most of what this build knows is some other one.
    let shipped: Value = serde_json::from_str(include_str!("../../../core/src/prices.json")).unwrap();
    let names = shipped["models"].as_object().unwrap().keys();
    let others: Map<_, _> = names.map(|name| (name.clone(), model("2026-11-01", "text"))).collect();
    let list = json!({ "anthropic": { "models": others }, "openai": { "models": models }, "seller": 1 }).to_string();
    let asked = serve(&internet, &list).await.to_lowercase();
    assert!(asked.starts_with("get /api.json http/1.1") && asked.contains("host: models.dev"), "{asked}");
    let known = timeout(Duration::from_secs(20), async {
        loop {
            let past = past(&core).await;
            if past.pricing.origin == Origin::Live {
                break past;
            }
        }
    });
    let known = known.await.expect("the prices arrive");
    let price = known.rows[0].price.as_ref().expect("it has a price now");
    assert_eq!((price.model.as_str(), price.rates.input, price.rates.cache_read), ("brand-new-1", 1000.0, 1000.0));
    let cost = (3 * 1000 + used.output_tokens * 2000) as f64 / 1e6;
    assert_eq!(known.rows[0].usage.cost_usd_equivalent, Some(cost));
    assert_eq!(known.pricing.models, unknown.pricing.models + 1, "only what an agent can work with is kept");
    let kept = std::fs::read_to_string(folder.data().join("prices.json")).unwrap();
    assert!(kept.contains("brand-new-1") && !kept.contains("painter"), "{kept}");

    let asked = api::usage::ThreadParams { thread_id: id, edges: known.edges.clone(), provider_id: None };
    let detail = core.call::<OfThread>(asked).await;
    assert_eq!((detail.turns.len(), detail.turns[0].turn_id, detail.thread.turns), (1, turn.id, 1));
    assert_eq!(detail.thread.usage, known.threads[0].usage);

    core.call::<Remove>(ThreadParams { thread_id: id }).await;
    assert_eq!(past(&core).await.threads[0].thread_id, id, "it can still come back");
    core.stop().await;
    // What counts is the model that ran, whatever was asked for.
    let other =
        "UPDATE turns SET data = json_set(data, '$.execution.effectiveModel', model, '$.execution.model', 'other');
                 UPDATE trash SET at = 0; UPDATE timers SET at = 0";
    folder.journal().execute_batch(other).unwrap();
    // The prices are of today, so nobody is asked for them. A second request would find no answer here.
    let core = Core::start_with(&folder, web()).await;
    assert!(core.call::<trash::Deleted>(Empty {}).await.read().unwrap().is_empty());
    let gone = past(&core).await;
    assert_eq!((gone.threads.len(), gone.projects[0].turns), (0, 1));
    assert_eq!((gone.rows[0].usage, gone.rows[0].price.as_ref()), (known.rows[0].usage, Some(price)));
    let Totals { by_thread, total } = core.call::<api::usage::Get>(AboutParams::default()).await;
    assert_eq!((by_thread.len(), total), (0, used));
    let left: String = folder.journal().query_row("SELECT data FROM turns", [], |row| row.get(0)).unwrap();
    assert!(!left.contains(&id.to_string()), "{left}");
    core.stop().await;
}

#[tokio::test]
async fn prices_come_from_where_the_machine_says_or_from_nowhere() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let place = "prices.test/list";
    internet.put(place, r#"{ "anthropic": { "models": {} }, "openai": { "models": {} } }"#);
    folder.offers("maker", &["brand-new-1"]);
    let start = async |source: &str| {
        let env = [("BOITE_WEB", internet.address.clone()), ("BOITE_MODEL_PRICES_URL", source.into())];
        Core::start_with(&folder, env).await
    };
    for source in ["", "prices.test"] {
        let mut core = start(source).await;
        let id = core.thread_with(&folder, "maker").await.id;
        core.change(id, json!({ "model": "brand-new-1" })).await;
        core.turn(id, "one").await;
        assert_eq!(past(&core).await.pricing.origin, Origin::Bundled);
        core.stop().await;
    }
    // One that lost its models is not taken for the prices of today, nor asked again and again.
    let core = start(&format!("https://{place}")).await;
    past(&core).await;
    soon("it is asked", async || !internet.asked(place).is_empty()).await;
    let logged = async || {
        let lines = core.call::<Read>(Query::default()).await;
        lines.iter().any(|it| it.line.message.contains("https://prices.test/list has only 0 of the "))
    };
    soon("it is refused", logged).await;
    assert_eq!(past(&core).await.pricing.origin, Origin::Bundled);
    assert_eq!((internet.asked(place).len(), internet.asked("models.dev/api.json").len()), (1, 0));
    core.stop().await;
}

#[tokio::test]
async fn prices_that_did_not_change_are_not_sent_again() {
    let folder = Folder::new();
    folder.offers("maker", &["brand-new-1"]);
    let source = "https://prices.test/list";
    let mut table: Value = serde_json::from_str(include_str!("../../../core/src/prices.json")).unwrap();
    let old = table["at"].as_i64().unwrap() + 1;
    (table["at"], table["source"], table["tag"]) = (json!(old), json!(source), json!("\"first\""));
    table["models"]["brand-new-1"] = json!([1000.0, 2000.0, null, null]);
    let kept = folder.data().join("prices.json");
    std::fs::create_dir_all(folder.data()).unwrap();
    std::fs::write(&kept, table.to_string()).unwrap();
    let (internet, rules) = (TcpListener::bind("127.0.0.1:0").await.unwrap(), folder.path().join("policy.json"));
    std::fs::write(&rules, r#"{ "modelPrices": false }"#).unwrap();
    let env = || {
        let web = ("BOITE_WEB", internet.local_addr().unwrap().to_string());
        [web, ("BOITE_MODEL_PRICES_URL", source.into()), ("BOITE_POLICY_FILE", rules.to_string_lossy().into_owned())]
    };

    // The administrator forbids the question. What is known still counts.
    let mut core = Core::start_with(&folder, env()).await;
    let id = core.thread_with(&folder, "maker").await.id;
    core.change(id, json!({ "model": "brand-new-1" })).await;
    core.turn(id, "one").await;
    let known = past(&core).await;
    assert_eq!((known.pricing.origin, known.pricing.updated_at), (Origin::Live, Time(old)));
    assert_eq!(known.rows[0].price.as_ref().map(|price| price.rates.input), Some(1000.0));
    core.stop().await;
    assert!(timeout(Duration::from_millis(200), internet.accept()).await.is_err(), "nobody was asked");

    std::fs::remove_file(&rules).unwrap();
    let core = Core::start_with(&folder, env()).await;
    past(&core).await;
    let (mut stream, _) = timeout(Duration::from_secs(20), internet.accept()).await.expect("it is asked").unwrap();
    let mut asked = vec![];
    while !asked.ends_with(b"\r\n\r\n") {
        stream.read_buf(&mut asked).await.unwrap();
    }
    let asked = String::from_utf8(asked).unwrap().to_lowercase();
    assert!(asked.contains("if-none-match: \"first\""), "{asked}");
    stream.write_all(b"HTTP/1.1 304 Not Modified\r\n\r\n").await.unwrap();
    soon("they are of today", async || past(&core).await.pricing.updated_at > Time(old)).await;
    let now = past(&core).await;
    assert_eq!((&now.rows[0].price, now.pricing.models), (&known.rows[0].price, known.pricing.models));
    core.stop().await;
    let table: Value = serde_json::from_slice(&std::fs::read(kept).unwrap()).unwrap();
    assert_eq!((&table["tag"], table["at"].as_i64() > Some(old)), (&json!("\"first\""), true));
}

#[tokio::test]
async fn turns_of_an_older_boite_are_told_apart() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for words in ["one", "one two"] {
        core.turn(id, words).await;
    }
    assert_eq!(past(&core).await.rows[0].estimated, 0);
    core.stop().await;
    let older = "UPDATE turns SET data = json_remove(data, '$.usage.buckets') WHERE rowid = 1";
    folder.journal().execute(older, ()).unwrap();
    let core = Core::start(&folder).await;
    let rows = past(&core).await.rows;
    assert_eq!((rows.len(), rows[0].reported, rows[0].estimated, rows[0].usage.input_tokens), (1, 2, 1, 3));
    core.stop().await;
}

#[tokio::test]
async fn an_answer_that_is_tried_again_counts_where_it_was_given() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let first = core.turn(thread.id, "one two three").await;
    let take_out = async |core: &Core| {
        core.rewind(thread.id, core.said_by(Role::User, thread.id).await[0]).await;
    };
    take_out(&core).await;
    let again = core.turn(thread.id, "one two").await;

    let now = past(&core).await;
    assert_eq!((now.threads.len(), now.threads[0].turns, now.threads[0].usage.input_tokens), (1, 2, 5));
    assert_eq!((now.projects.len(), now.projects[0].project_id), (1, thread.project_id));
    let asked = api::usage::ThreadParams { thread_id: thread.id, edges: now.edges, provider_id: None };
    let Detail { thread: whole, turns, .. } = core.call::<OfThread>(asked).await;
    let ids: Vec<_> = turns.iter().map(|turn| turn.turn_id).collect();
    assert_eq!((whole.turns, ids), (2, vec![first.id, again.id]));
    let about = AboutParams { thread_id: Some(thread.id) };
    assert_eq!(core.call::<api::usage::Get>(about).await.total.input_tokens, 5);

    // It goes for good while the second answer can still be put back.
    take_out(&core).await;
    core.call::<Remove>(ThreadParams { thread_id: thread.id }).await;
    core.stop().await;
    folder.journal().execute_batch("UPDATE trash SET at = 0; UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    assert!(core.call::<trash::Deleted>(Empty {}).await.read().unwrap().is_empty());
    let gone = past(&core).await;
    assert_eq!((gone.threads.len(), gone.projects[0].project_id, gone.projects[0].turns), (0, None, 2));
    core.stop().await;
}

#[tokio::test]
async fn what_is_put_away_still_counts_and_what_was_private_never_did() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let secret = core.incognito("echo").await.id;
    core.turn(secret, "nobody may know").await;
    core.rewind(secret, core.said_by(Role::User, secret).await[0]).await;
    core.turn(secret, "nobody").await;
    assert_eq!(past(&core).await.incognito.input_tokens, 4);
    core.call::<Remove>(ThreadParams { thread_id: secret }).await;
    assert!(past(&core).await.rows.is_empty());

    let thread = core.thread(&folder).await;
    core.turn(thread.id, "one two").await;
    let phone = paired(&core).await;
    let edges = || vec![Time(0), Time(Time::now().0 + 86_400_000)];
    let asked = |project_id| HistoryParams { edges: edges(), provider_id: None, project_id };
    let before = phone.call::<History>(&asked(None)).await.unwrap();
    assert_eq!((before.threads.len(), before.projects.len()), (1, 1));

    // The owner puts the project away: it still counts, for them by its name, and for a phone in the sum alone.
    core.ask::<projects::Remove>(json!({ "projectId": thread.project_id })).await;
    let owner = past(&core).await;
    assert_eq!((owner.projects[0].removed, owner.projects[0].turns, owner.threads.len()), (true, 1, 1));
    let hidden = phone.call::<History>(&asked(None)).await.unwrap();
    assert_eq!((json!(hidden.rows), hidden.threads.len(), hidden.projects.len()), (json!(before.rows), 0, 0));
    assert!(phone.call::<History>(&asked(Some(thread.project_id))).await.unwrap().rows.is_empty());
    let of = api::usage::ThreadParams { thread_id: thread.id, edges: edges(), provider_id: None };
    let refused = phone.call::<OfThread>(&of).await.expect_err("it does not see that conversation");
    assert_eq!(refused.data, Some(json!({ "field": "threadId", "threadId": thread.id })));

    core.ask::<projects::Add>(json!({ "path": thread.cwd })).await;
    let back = phone.call::<History>(&asked(None)).await.unwrap();
    assert_eq!((json!(back.rows), back.threads.len(), back.projects.len()), (json!(before.rows), 1, 1));
    core.stop().await;
}
