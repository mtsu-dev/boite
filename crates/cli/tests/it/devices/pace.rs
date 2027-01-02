//! What a client that is far away hears of a text while it is written: the same words, in fewer frames. And how a long
//! answer or a long request lets everything else through.

use crate::{
    core::{Core, Folder, PATIENCE, soon},
    drafts::keep,
};
use api::{
    PACED, PACED_PIECE, PIECE_MARK, PROTOCOL, attachments, close, composer, logs,
    messages::{Attachment, Kind, Part},
    settings,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{fs, future::ready, pin::pin, time::Instant};
use tokio::{
    net::{TcpSocket, TcpStream},
    time::timeout,
};
use yawc::{Frame, OpCode, Options, WebSocket};

type Far = WebSocket<TcpStream>;

/// A page that another program of this machine passes on: it asks for another host. What it did not read yet waits in
/// the core, for little of it fits on the way.
async fn passed_on(core: &Core) -> Far {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(16 << 10).unwrap();
    let stream = socket.connect(core.url.trim_start_matches("http://").parse().unwrap()).await.unwrap();
    WebSocket::handshake("ws://box.example/rpc".parse().unwrap(), stream, Options::default()).await.unwrap()
}

async fn ask(far: &mut Far, id: u64, method: &str, params: Value) {
    let asked = json!({ "id": id, "method": method, "params": params, "progress": true });
    far.send(Frame::text(asked.to_string())).await.unwrap();
}

async fn greet(far: &mut Far, core: &Core, accepts: &[&str]) {
    let client = json!({ "name": "far", "version": "1" });
    let hello = json!({ "protocolVersion": PROTOCOL, "token": core.token, "client": client, "accepts": accepts });
    ask(far, 1, "hello", hello).await;
}

/// The next message, and what the line before it says if it is a piece.
async fn next(far: &mut Far) -> (Option<Value>, String) {
    let mut said = pin!(far.filter(|frame| ready(frame.opcode() == OpCode::Text)));
    let frame = timeout(PATIENCE, said.next()).await.expect("there is more").expect("it stays connected");
    let text = String::from_utf8(frame.payload().to_vec()).unwrap();
    match text.strip_prefix(PIECE_MARK).and_then(|piece| piece.split_once('\n')) {
        Some((line, piece)) => (Some(serde_json::from_str(line).unwrap()), piece.into()),
        None => {
            let said = serde_json::from_str::<Value>(&text).unwrap();
            // To no id, that one which was given up is no request.
            assert!(said["error"].is_null() || said["id"].is_null(), "{text}");
            (None, text)
        }
    }
}

/// A file that nothing makes much smaller.
fn noise(seed: u32, bytes: usize) -> Attachment {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    let data = BASE64_STANDARD.encode((0..bytes).map(|_| next()).collect::<Vec<_>>());
    Attachment { kind: Kind::File, mime_type: "application/octet-stream".into(), data, name: Some("noise.bin".into()) }
}

/// A file that a draft names, as whoever asks for it has to know.
async fn drafted(core: &Core, seed: u32, bytes: usize) -> Value {
    let file = keep(core, noise(seed, bytes)).await;
    let input = json!({ "text": "", "attachments": [file], "queued": [], "paused": false });
    let draft =
        json!({ "section": "drafts", "id": seed.to_string(), "expectedRevision": 0, "value": { "input": input } });
    assert!(core.ask::<composer::Put>(draft).await.accepted);
    json!({ "assetId": file["assetId"] })
}

#[tokio::test]
async fn a_distant_client_hears_a_text_in_fewer_frames() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    ask(&mut far, 2, "threads.subscribe", json!({ "threadId": thread })).await;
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

#[tokio::test]
async fn a_long_answer_lets_the_others_through() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    let largest = attachments::LARGEST as usize;
    let files = [drafted(&core, 2, largest).await, drafted(&core, 3, largest).await];
    for (id, file) in (2..).zip(&files) {
        ask(&mut far, id, "composer.asset.get", file.clone()).await;
    }
    // Nothing of them is read until both are there: whoever asks for the second one after that has it.
    core.ask::<composer::AssetGet>(files[1].clone()).await;
    let mut left = [(2, None), (3, None)];
    let take = |left: &mut [(u64, Option<u64>); 2], line: &Value| {
        let of = left.iter_mut().find(|(id, _)| line["id"] == *id).unwrap();
        of.1 = Some(of.1.unwrap_or(line["total"].as_u64().unwrap()) - line["bytes"].as_u64().unwrap());
    };
    // Both are on their way before the short one is asked for, and that is answered before any more of them is read.
    while left.iter().any(|(_, left)| left.is_none()) {
        if let (Some(line), _) = next(&mut far).await {
            take(&mut left, &line);
        }
    }
    ask(&mut far, 4, "settings.set", json!({ "keepAwake": false })).await;
    core.hear::<settings::Updated>(|settings::Updated(all)| json!(all)["keepAwake"] == false).await;
    loop {
        let (line, text) = next(&mut far).await;
        match line {
            Some(line) => take(&mut left, &line),
            None if serde_json::from_str::<Value>(&text).unwrap()["id"] == 4 => break,
            None => {}
        }
    }
    let most = 2 << 20;
    assert!(left.iter().all(|(_, left)| *left > Some(most)), "the answer came before most of both files: {left:?}");
    while left.iter().any(|(_, left)| *left > Some(0)) {
        if let (Some(line), _) = next(&mut far).await {
            take(&mut left, &line);
        }
    }
    core.stop().await;
}

#[tokio::test]
async fn few_pieces_are_on_the_way_to_a_client_that_says_when_it_has_one() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[PACED]).await;
    let file = drafted(&core, 5, 1 << 20).await;
    ask(&mut far, 2, "composer.asset.get", file).await;
    let mut pieces = vec![];
    while pieces.len() < 2 {
        if let (Some(line), text) = next(&mut far).await {
            assert_eq!((line["bytes"].as_u64(), text.len()), (Some(PACED_PIECE as u64), PACED_PIECE));
            pieces.push((line, text));
        }
    }
    ask(&mut far, 3, "settings.get", json!({})).await;
    loop {
        let (line, text) = next(&mut far).await;
        assert_eq!(line, None, "it has two and said so of none: nothing more of it comes");
        if serde_json::from_str::<Value>(&text).unwrap()["id"] == 3 {
            break;
        }
    }
    let (mut said, mut whole) = (0, String::new());
    while said < pieces.len() {
        let (line, text) = &pieces[said];
        whole += text;
        let total = line["total"].as_u64().unwrap() as usize;
        far.send(Frame::text(format!("{PIECE_MARK}{line}\n"))).await.unwrap();
        said += 1;
        while said == pieces.len() && whole.len() < total {
            if let (Some(line), text) = next(&mut far).await {
                pieces.push((line, text));
            }
        }
    }
    let answer = serde_json::from_str::<Value>(&whole).unwrap();
    assert_eq!(answer["result"]["data"].as_str().map(str::len), Some((1_usize << 20).div_ceil(3) * 4));
    core.stop().await;
}

#[tokio::test]
async fn a_long_request_lets_the_others_through() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    let file = noise(2, 300_000);
    let asked = json!({ "id": 2, "method": "composer.asset.put", "params": { "attachment": file } }).to_string();
    let pieces = asked.as_bytes().chunks(16 << 10).collect::<Vec<_>>();
    let mut said = vec![];
    for (at, piece) in pieces.iter().enumerate() {
        let line = json!({ "id": 2, "more": at + 1 < pieces.len() });
        let piece = format!("{PIECE_MARK}{line}\n{}", std::str::from_utf8(piece).unwrap());
        far.send(Frame::text(piece)).await.unwrap();
        if at == 3 {
            ask(&mut far, 3, "settings.get", json!({})).await;
        }
    }
    let id = loop {
        match next(&mut far).await {
            (Some(line), rest) => {
                assert_eq!((&line["id"], &*rest), (&json!(2), ""));
                said.push("piece");
            }
            (None, text) => {
                let answer = serde_json::from_str::<Value>(&text).unwrap();
                match answer["id"].as_u64() {
                    Some(3) => said.push("settings"),
                    Some(2) => break answer["result"]["assetId"].as_str().unwrap().to_owned(),
                    _ => {}
                }
            }
        }
    };
    assert_eq!(said.iter().filter(|said| **said == "piece").count(), pieces.len(), "each is acknowledged: {said:?}");
    assert_eq!(said.iter().position(|said| *said == "settings"), Some(4), "{said:?}");
    let kept = keep(&core, file).await;
    assert_eq!(kept["assetId"], id, "it is whole");
    core.stop().await;
}

#[tokio::test]
async fn requests_that_are_given_up_leave_their_place() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    // More of them than may be under way at once.
    for id in 2..6 {
        for (more, text) in [(true, "{\"method\":"), (false, " ")] {
            let line = json!({ "id": id, "more": more });
            far.send(Frame::text(format!("{PIECE_MARK}{line}\n{text}"))).await.unwrap();
        }
    }
    ask(&mut far, 6, "settings.get", json!({})).await;
    while !matches!(next(&mut far).await, (None, text) if text.contains("\"id\":6")) {}
    core.stop().await;
}

/// What a client is told as its connection ends.
async fn ends(far: &mut Far) -> (Option<u16>, String) {
    let mut closes = pin!(far.filter(|frame| ready(frame.opcode() == OpCode::Close)));
    let frame = timeout(PATIENCE, closes.next()).await.expect("it ends").expect("it says why");
    (frame.close_code().map(u16::from), frame.close_reason().unwrap().unwrap_or_default().into())
}

#[tokio::test]
async fn a_client_that_sends_too_much_is_told_so() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    for id in 2..5 {
        let line = json!({ "id": id, "more": true });
        far.send(Frame::text(format!("{PIECE_MARK}{line}\n{{"))).await.unwrap();
    }
    let (code, reason) = ends(&mut far).await;
    assert_eq!(code, Some(close::TOO_MUCH), "{reason}");
    assert!(reason.contains("2 long requests"), "{reason}");
    core.stop().await;
}

#[tokio::test]
async fn a_hello_is_text() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    let client = json!({ "name": "far", "version": "1" });
    let hello = json!({ "protocolVersion": PROTOCOL, "token": core.token, "client": client });
    let hello = json!({ "id": 1, "method": "hello", "params": hello });
    far.send(Frame::binary(hello.to_string())).await.unwrap();
    assert_eq!(ends(&mut far).await.0, Some(close::UNAUTHORIZED));
    core.stop().await;
}

/// Its bytes in base64 are more than may pile up for a client that does not follow.
#[tokio::test]
async fn a_large_file_that_was_published_comes_whole() {
    let folder = Folder::new();
    let bytes = 25 << 20;
    fs::write(folder.path().join("project/big.bin"), vec![7; bytes]).unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/run boite attach big.bin").await;
    let messages = core.messages(thread).await;
    let shown = messages.iter().find_map(|message| match message.parts.last()?.read().unwrap() {
        Part::Artifact(artifact) => Some((message.head.id, artifact.id)),
        _ => None,
    });
    let (message, artifact) = shown.expect("it is published");
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    let asked = json!({ "threadId": thread, "messageId": message, "artifactId": artifact, "ticket": false });
    ask(&mut far, 2, "artifacts.read", asked).await;
    let (mut came, mut total) = (0, None);
    while total.is_none_or(|total| came < total) {
        if let (Some(line), piece) = next(&mut far).await {
            came += piece.len() as u64;
            total = line["total"].as_u64();
        }
    }
    assert!(came > bytes.div_ceil(3) as u64 * 4, "{came}");
    core.stop().await;
}

#[tokio::test]
async fn a_client_that_is_lost_said_no_farewell() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut far = passed_on(&core).await;
    greet(&mut far, &core, &[]).await;
    next(&mut far).await;
    far.send(Frame::pong("boite")).await.unwrap();
    drop(far);
    let mut left = vec![];
    soon("the log says that it left", async || {
        left = core.ask::<logs::Read>(json!({ "search": "from far closed after" })).await;
        !left.is_empty()
    })
    .await;
    let line = &left[0].line;
    assert!(line.level == logs::Level::Info && line.message.ends_with(": the client closed it"), "{line:?}");
    core.stop().await;
}
