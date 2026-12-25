//! What a chat app of this machine is told of the work, with one that this test plays.

#[cfg(unix)]
use crate::core::PATIENCE;
use crate::core::{Core, Folder};
use api::presence::{Set, SetParams, Status};
use client::Client;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio::time::timeout;

/// Where a chat app listens, by the name that a client is told.
#[cfg(unix)]
struct App(&'static str, tokio::net::UnixListener);
#[cfg(windows)]
struct App(&'static str, tokio::net::windows::named_pipe::NamedPipeServer);

#[cfg(unix)]
impl App {
    fn new(run: &std::path::Path) -> Self {
        // A Mac has no room for the longer one in the path of a socket, and none of the apps that are there.
        let mac = cfg!(target_os = "macos");
        let name = if mac { "discord-ipc-0" } else { "app/com.discordapp.Discord/discord-ipc-0" };
        std::fs::create_dir_all(run.join(name).parent().unwrap()).unwrap();
        Self(name, tokio::net::UnixListener::bind(run.join(name)).unwrap())
    }

    async fn accept(self) -> tokio::net::UnixStream {
        self.1.accept().await.unwrap().0
    }
}

#[cfg(windows)]
impl App {
    fn new(_run: &std::path::Path) -> Self {
        let options = tokio::net::windows::named_pipe::ServerOptions::new();
        Self("discord-ipc-0", options.create(r"\\.\pipe\discord-ipc-0").unwrap())
    }

    async fn accept(self) -> tokio::net::windows::named_pipe::NamedPipeServer {
        self.1.connect().await.unwrap();
        self.1
    }
}

async fn hear(app: &mut (impl AsyncReadExt + Unpin)) -> Option<(u32, Value)> {
    let (what, length) = (app.read_u32_le().await.ok()?, app.read_u32_le().await.unwrap());
    let mut body = vec![0; length as usize];
    app.read_exact(&mut body).await.unwrap();
    Some((what, serde_json::from_slice(&body).unwrap()))
}

async fn say(app: &mut (impl AsyncWriteExt + Unpin), body: Value) {
    let body = body.to_string();
    app.write_u32_le(1).await.unwrap();
    app.write_u32_le(body.len() as u32).await.unwrap();
    app.write_all(body.as_bytes()).await.unwrap();
}

/// A bridge that somebody starts from a service has no folder of the session, and listens where it is told.
#[cfg(unix)]
#[tokio::test]
async fn a_chat_app_from_outside_the_session_is_found() {
    let folder = Folder::new();
    let [session, other] = ["run", "tmp"].map(|name| folder.path().join(name));
    std::fs::create_dir_all(&session).unwrap();
    let app = App::new(&other);
    let env = [("XDG_RUNTIME_DIR", session), ("TMPDIR", other)];
    let core = Core::start_with(&folder, env.map(|(name, path)| (name, path.to_string_lossy().into_owned()))).await;
    let (desktop, ..) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    assert!(desktop.call::<Set>(&doing("2 agents")).await.unwrap().active);
    let mut app = timeout(PATIENCE, app.accept()).await.expect("it is spoken to");
    assert_eq!(hear(&mut app).await.unwrap().0, 0);
    core.stop().await;
}

fn doing(details: &str) -> SetParams {
    serde_json::from_value(json!({ "activity": { "details": details, "startedAt": 5, "button": "Boite" } })).unwrap()
}

#[tokio::test]
async fn a_chat_app_shows_the_work_until_the_desktop_app_leaves() {
    let folder = Folder::new();
    let run = folder.path().join("run");
    let listener = App::new(&run);
    let name = listener.0;
    let mut core = Core::start_with(&folder, [("XDG_RUNTIME_DIR", run.to_string_lossy().into_owned())]).await;
    let refused = core.client.call::<Set>(&doing("2 agents")).await.unwrap_err();
    assert!(refused.message.contains("desktop app"), "{}", refused.message);

    let (desktop, ..) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
    assert!(desktop.call::<Set>(&doing("2 agents")).await.unwrap().active);
    let mut app = listener.accept().await;
    assert_eq!(hear(&mut app).await.unwrap(), (0, json!({ "v": 1, "client_id": "1575628367301058630" })));
    say(&mut app, json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "user": { "username": "ada" } } })).await;
    let shown = hear(&mut app).await.unwrap().1;
    let activity = &shown["args"]["activity"];
    assert_eq!((&activity["name"], &activity["details"]), (&json!("Boite Dev"), &json!("2 agents")));
    assert_eq!((&activity["timestamps"]["start"], &activity["buttons"][0]["label"]), (&json!(5), &json!("Boite")));
    say(&mut app, json!({ "cmd": "SET_ACTIVITY", "evt": null })).await;
    let status = core.hear::<Status>(|status| !status.targets.is_empty()).await;
    let target = (&*status.targets[0].socket, status.targets[0].user.as_deref());
    assert_eq!(target, (name, Some("ada")));

    // It takes few changes, so it is told the last of many.
    for details in ["3 agents", "4 agents", "5 agents"] {
        desktop.call::<Set>(&doing(details)).await.unwrap();
    }
    assert_eq!(hear(&mut app).await.unwrap().1["args"]["activity"]["details"], "5 agents");

    drop(desktop);
    assert_eq!(hear(&mut app).await.unwrap().1["args"].get("activity"), None);
    assert!(hear(&mut app).await.is_none());
    assert!(!core.hear::<Status>(|status| status.targets.is_empty()).await.active);
    core.stop().await;
}
