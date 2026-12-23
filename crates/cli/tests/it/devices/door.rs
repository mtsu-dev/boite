//! What the core says to whoever knocks, before it knows who that is.

use super::{Phone, nobody, refusal};
use crate::core::{Core, Folder};
use api::{
    code,
    core::Hello,
    devices::{Pair, PairParams},
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpStream,
};

/// How a connection to `address` ends that says these headers and then nothing of sense: with the status of the
/// answer, or the code of the close.
pub fn knock(address: &str, headers: &str) -> u16 {
    let mut stream = TcpStream::connect(address).unwrap();
    let request = format!(
        "GET /rpc HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: MDEyMzQ1Njc4OWFiY2RlZg==\r\n{headers}\r\n\r\n"
    );
    stream.write_all(&[request.as_bytes(), b"\x81\x82\0\0\0\0hi"].concat()).unwrap();
    let mut answer = [0; 2048];
    let mut read = 0;
    loop {
        let head = answer[..read].windows(4).position(|end| end == b"\r\n\r\n").map(|at| at + 4);
        match head.map(|head| (&answer[9..12], closing(&answer[head..read]))) {
            Some((b"101", Some(code))) => return code,
            Some((status, _)) if status != b"101" => return std::str::from_utf8(status).unwrap().parse().unwrap(),
            _ => read += Some(stream.read(&mut answer[read..]).unwrap()).filter(|more| *more > 0).unwrap(),
        }
    }
}

/// The code of the close among these frames. A core that did not change yet says why in a text before it.
fn closing(frames: &[u8]) -> Option<u16> {
    match *frames {
        [0x88, _, high, low, ..] => Some(u16::from_be_bytes([high, low])),
        [_, 126, high, low, ..] => closing(frames.get(4 + usize::from(u16::from_be_bytes([high, low]))..)?),
        [_, length, ..] => closing(frames.get(2 + usize::from(length)..)?),
        _ => None,
    }
}

/// The status, the headers and the text that a request is answered with.
fn answered(core: &Core, request: &str, headers: &str) -> (String, String, String) {
    let host = core.url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).unwrap();
    let host = if headers.contains("Host: ") { String::new() } else { format!("Host: {host}\r\n") };
    write!(stream, "{request} HTTP/1.1\r\n{host}Connection: close\r\n{headers}\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head[9..12].into(), head.to_lowercase(), body.into())
}

#[tokio::test]
async fn the_door_tells_a_stranger_nothing_and_ends_only_the_core_that_is_meant() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let pid = core.pid();

    let health = |headers: &str| serde_json::from_str::<Value>(&answered(&core, "GET /health", headers).2).unwrap();
    let near = health("");
    assert_eq!((&near["ok"], &near["pid"]), (&json!(true), &json!(pid)));
    assert!(near["version"].is_string());
    for far in ["Host: box.tail.ts.net\r\n", "X-Forwarded-Proto: https\r\n", "Tailscale-Funnel-Request: ?1\r\n"] {
        assert_eq!(health(far), json!({ "ok": true }), "{far}");
    }

    let token = format!("Authorization: Bearer {}\r\n", core.token);
    let another = format!("POST /shutdown-if-idle?pid={}", pid + 1);
    for (request, headers, status) in [
        ("GET /shutdown", token.as_str(), "405"),
        ("POST /shutdown", "", "401"),
        ("POST /shutdown", "Authorization: Bearer made-up\r\n", "401"),
        ("POST /shutdown", &format!("Host: box.tail.ts.net\r\n{token}"), "403"),
        ("POST /shutdown", &format!("X-Real-Ip: 192.0.2.1\r\n{token}"), "403"),
        ("POST /shutdown-if-idle", &token, "412"),
        ("POST /shutdown-for-update", &token, "412"),
        (&another, &token, "412"),
    ] {
        let (found, head, body) = answered(&core, request, headers);
        assert_eq!(found, status, "{request} {body}");
        assert_eq!(found == "405", head.contains("\r\nallow: post"), "{head}");
    }

    let (status, head, page) = answered(&core, "GET /", "");
    assert_eq!(status, "200");
    assert!(page.contains("Boite core is running; the UI is not built"), "{page}");
    assert!(head.contains("x-frame-options: sameorigin"), "{head}");

    let (status, _, body) = answered(&core, &format!("POST /shutdown-if-idle?pid={pid}"), &token);
    assert_eq!(
        (status.as_str(), serde_json::from_str::<Value>(&body).unwrap()),
        ("202", json!({ "ok": true, "pid": pid }))
    );
    core.ended().await;
}

#[tokio::test]
async fn whoever_shows_nothing_good_is_told_what_is_wrong_with_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let link = core.call::<Pair>(PairParams::default()).await;
    let hello = || Phone::new().offer(&link.grant);
    let nonce = |nonce: String| Hello { nonce: Some(nonce), ..hello() };
    let token = |token: &str| Hello { token: Some(token.into()), ..nobody() };
    let what = "hello takes a token, a grant, a group ticket or a device signature";
    for (hello, code, why) in [
        (nobody(), code::UNAUTHORIZED, what),
        (Hello { token: Some(core.token.clone()), nonce: None, ..hello() }, code::UNAUTHORIZED, what),
        (token("made-up"), code::UNAUTHORIZED, "the token is wrong"),
        (nonce("short".into()), code::INVALID_PARAMS, "nonce must be 16 to 256 characters, got 5"),
        (nonce("n".repeat(257)), code::INVALID_PARAMS, "nonce must be 16 to 256 characters, got 257"),
        (
            Hello { nonce: Some("a nonce of the page".into()), ..token(&core.token) },
            code::INVALID_PARAMS,
            "nonce goes with a grant; a hello with a token takes none",
        ),
        (Hello { protocol_version: 1, ..hello() }, code::INVALID_PARAMS, "protocolVersion must be 2"),
        (
            Phone::new().offer("made-up"),
            code::UNAUTHORIZED,
            "the pairing link was already used, expired, or never issued",
        ),
    ] {
        let refused = refusal(&core, &hello).await;
        assert_eq!((refused.code, refused.message.as_str()), (code, why));
        if why.starts_with("nonce") {
            assert_eq!(refused.data, Some(json!({ "field": "nonce", "min": 16, "max": 256 })));
        }
    }
    // None of them spent the link.
    client::Client::open(&core.url, &hello()).await.unwrap();
    core.stop().await;
}
