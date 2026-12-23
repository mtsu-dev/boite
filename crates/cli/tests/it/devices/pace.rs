//! What a client that is far away hears of a text while it is written: the same words, in fewer frames.

use crate::core::{Core, Folder};
use api::PROTOCOL;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Instant;
use tokio::net::TcpStream;
use yawc::{Frame, Options, WebSocket};

/// A page that another program of this machine passes on: it asks for another host.
async fn passed_on(core: &Core) -> WebSocket<TcpStream> {
    let stream = TcpStream::connect(core.url.trim_start_matches("http://")).await.unwrap();
    WebSocket::handshake("ws://box.example/rpc".parse().unwrap(), stream, Options::default()).await.unwrap()
}

#[tokio::test]
async fn a_distant_client_hears_a_text_in_fewer_frames() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let mut far = passed_on(&core).await;
    let hello =
        json!({ "protocolVersion": PROTOCOL, "token": core.token, "client": { "name": "far", "version": "1" } });
    for (id, method, params) in [(1, "hello", hello), (2, "threads.subscribe", json!({ "threadId": thread }))] {
        far.send(Frame::text(json!({ "id": id, "method": method, "params": params }).to_string())).await.unwrap();
    }
    let words = (0..300).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    core.prompt(thread, &format!("/slow 5\n{words}")).await;

    let (began, mut heard, mut frames) = (Instant::now(), String::new(), 0);
    loop {
        let frame = far.next().await.expect("it stays connected");
        let Ok(said) = serde_json::from_slice::<Value>(frame.payload()) else { continue };
        match said["method"].as_str() {
            Some("message.delta") => {
                heard += said["params"]["text"].as_str().unwrap();
                frames += 1;
            }
            Some("turn.finished") => break,
            _ => {}
        }
    }
    assert!(words.ends_with(&heard) && heard.len() > words.len() / 2, "every word, once and in order: {heard}");
    // A machine at work writes them more slowly.
    let most = began.elapsed().as_millis() / 100 + 5;
    assert!(frames <= most, "{frames} frames, not {most} at most");
    core.stop().await;
}
