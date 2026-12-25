//! The way to a machine through another one: where it leads, and when it ends.

use super::{dial, join, let_in, through};
use crate::{
    core::{Core, Folder, soon},
    devices::Phone,
    workspace::{answered, fetch},
};
use api::{
    ById, Time, close, code,
    files::{self, Content, FileContent},
    group::{MachineParams, Remove, RevokeDevice},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::TcpStream;
use yawc::{Frame, OpCode, WebSocket};

/// The code that a connection ends with.
async fn ended(line: &mut WebSocket<TcpStream>) -> Option<u16> {
    while let Some(frame) = line.next().await {
        if frame.opcode() == OpCode::Close {
            return frame.close_code().map(u16::from);
        }
    }
    None
}

#[tokio::test]
async fn a_way_through_a_machine_lasts_as_long_as_what_it_stands_on() {
    let folders = [Folder::new(), Folder::new()];
    let (mut near, mut far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (near_id, far_id) = join(&mut near, &mut far).await;
    let nobody = "f".repeat(64);
    for path in [format!("{nobody}/file/x"), format!("{near_id}/file/x"), format!("{far_id}/file/unknown")] {
        assert_eq!(fetch(&near.url, &format!("/group/relay/{path}"), "").0, "404", "{path}");
    }
    let mut line = dial(&near, &far_id).await;
    let hello = json!({ "id": 1, "method": "hello", "params": { "pad": "x".repeat(70 * 1024) } });
    line.send(Frame::text(hello.to_string())).await.unwrap();
    assert_eq!(ended(&mut line).await, Some(close::UNAUTHORIZED), "a hello is short");

    let phones = [Phone::new(), Phone::new()];
    for phone in &phones {
        let_in(phone, &near, &mut far, &far_id).await;
    }
    let go = async |near: &Core, phone: &Phone| {
        let proof = json!(phone.proof(&near_id, Time::now()).device);
        through(near, &far_id, &phone.proof(&far_id, Time::now()), proof).await
    };
    let (_, mut line) = go(&near, &phones[0]).await;
    near.call::<RevokeDevice>(ById { id: phones[0].id.clone() }).await;
    assert_eq!(ended(&mut line).await, Some(close::DEVICE_REVOKED));

    far.crash().await;
    let (there, _) = go(&near, &phones[1]).await;
    assert_eq!(there["error"]["code"], code::UNAVAILABLE, "{there}");
    let _far = Core::start(&folders[1]).await;
    soon("it is found again", async || go(&near, &phones[1]).await.0["result"].is_object()).await;
    let (_, mut line) = go(&near, &phones[1]).await;
    near.call::<Remove>(MachineParams { core_id: far_id.clone() }).await;
    assert!(ended(&mut line).await.is_some(), "it left the group");
}

#[tokio::test]
async fn a_page_of_the_owner_copies_a_picture_through_a_machine() {
    let folders = [Folder::new(), Folder::new()];
    let (mut near, mut far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (_, far_id) = join(&mut near, &mut far).await;
    let thread = far.thread(&folders[1]).await.id;
    std::fs::write(folders[1].path().join("project/shot.png"), b"\x89PNG").unwrap();
    let read = far.ask::<files::Read>(json!({ "threadId": thread, "path": "shot.png" })).await;
    let FileContent { content: Content::Image(shot), .. } = read else { panic!() };
    for (core, path) in [(&far, shot.url.clone()), (&near, format!("/group/relay/{far_id}{}", shot.url))] {
        for (page, may) in [("tauri://localhost", true), ("https://example.com", false)] {
            let (head, _) = answered(&core.url, &path, &format!("Origin: {page}\r\n"));
            let head = head.to_lowercase();
            assert!(head.starts_with("http/1.1 200") && head.contains("vary: origin"), "{head}");
            assert_eq!(head.contains(&format!("access-control-allow-origin: {page}")), may, "{head}");
        }
    }
}
