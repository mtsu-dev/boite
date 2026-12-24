//! A machine that reaches the internet only by the proxy of its network.

use crate::{
    core::{Core, Folder, soon},
    internet::Internet,
};
use api::{
    Time,
    usage::{History, HistoryParams},
};
use serde_json::json;

#[tokio::test]
async fn the_internet_is_asked_by_the_proxy_of_the_machine() {
    // A proxy is told the whole address, or the server it leads to when nobody on the way may read what is said.
    let whole = ("http://prices.test/list", "prices.testhttp://prices.test/list");
    let way = ("https://prices.test/list", "prices.test:443prices.test:443");
    for (source, asked) in [whole, way] {
        let (folder, proxy) = (Folder::new(), Internet::new().await);
        folder.offers("maker", &["brand-new-1"]);
        let env = [
            ("BOITE_WEB", String::new()),
            ("BOITE_MODEL_PRICES_URL", source.into()),
            ("HTTP_PROXY", proxy.address.clone()),
            ("HTTPS_PROXY", format!("http://{}", proxy.address)),
            ("NO_PROXY", String::new()),
        ];
        let mut core = Core::start_with(&folder, env).await;
        let id = core.thread_with(&folder, "maker").await.id;
        core.change(id, json!({ "model": "brand-new-1" })).await;
        core.turn(id, "one").await;
        let edges = vec![Time(0), Time::now()];
        core.call::<History>(HistoryParams { edges, provider_id: None, project_id: None }).await;
        soon("the proxy is asked", async || !proxy.asked(asked).is_empty()).await;
        core.stop().await;
    }
}
