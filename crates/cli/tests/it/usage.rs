use crate::core::{Core, Folder};
use api::{
    Empty, Time,
    threads::{Remove, ThreadParams, Update},
    trash,
    turns::Usage,
    usage::{GetParams, History, HistoryParams, OfThread, Origin, Past, Totals},
};
use serde_json::json;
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
    let mut core = Core::start_with(&folder, web()).await;
    let id = core.thread(&folder).await.id;
    let model = json!({ "threadId": id, "model": "brand-new-1-20261201" });
    core.call::<Update>(serde_json::from_value(model).unwrap()).await;
    let turn = core.prompt(id, "one two three").await;
    let used = core.finished(turn.id).await.usage.expect("the agent says what it used");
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
    let list = json!({ "anthropic": { "models": {} }, "openai": { "models": models }, "seller": 1 }).to_string();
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
    let Totals { by_thread, total } = core.call::<api::usage::Get>(GetParams::default()).await;
    assert_eq!((by_thread.len(), total), (0, used));
    let left: String = folder.journal().query_row("SELECT data FROM turns", [], |row| row.get(0)).unwrap();
    assert!(!left.contains(&id.to_string()), "{left}");
    core.stop().await;
}
