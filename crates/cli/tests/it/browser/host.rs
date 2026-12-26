//! The desktop app of this machine, which shows the tabs in its own window. Here its views are those of a Chrome: the
//! test carries the orders of the core to it, and what it says back.

use super::{Typed, pages::serve, start, target};
use crate::core::{Core, Folder, PATIENCE, soon};
use api::{
    Empty,
    browser::{self, Changed, FrameAnswer, HostAttach, HostMessage, HostReply, HostReplyParams, Status, StreamPath},
    threads::ThreadParams,
};
use client::Client;
use host::{Driven, drive};
use serde_json::json;
use std::{process::Stdio, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{
        Mutex,
        mpsc::{UnboundedReceiver, unbounded_channel},
        watch,
    },
    task::JoinSet,
    time::timeout,
};

struct App {
    chrome: Driven,
    /// What the core orders of its views.
    orders: UnboundedReceiver<String>,
    /// Whether it says where a window that a page opened is.
    tells: watch::Sender<bool>,
    /// What it carries, for as long as it is there.
    _carries: JoinSet<()>,
}

impl App {
    async fn attach(core: &Core, folder: &Folder) -> Self {
        let program = host::locate("chrome-headless-shell").or_else(|| ::browser::find().ok()).unwrap();
        let mut command = Command::new(program);
        command.args(["--headless=new", "--remote-debugging-pipe", "--no-first-run", "--mute-audio"]);
        command.args(["--password-store=basic", "--use-mock-keychain", "--window-size=1280,800"]);
        command.arg(format!("--user-data-dir={}", folder.path().join("app").display()));
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut chrome = drive(command).unwrap();
        let (to, from) = chrome.pipe.take().unwrap();
        let to = Arc::new(Mutex::new(to));
        let (client, _, mut events) = Client::connect(&core.url, &core.token, "shell").await.unwrap();
        client.call::<HostAttach>(&Empty {}).await.unwrap();
        let client = Arc::new(client);
        let (heard, orders) = unbounded_channel();
        let (tells, may_tell) = watch::channel(true);
        let mut carries = JoinSet::new();
        carries.spawn(async move {
            while let Some(told) = events.next().await {
                if told.is::<HostMessage>() {
                    let HostMessage { message, .. } = told.read().unwrap();
                    heard.send(message.clone()).ok();
                    let (to, mut may_tell) = (to.clone(), may_tell.clone());
                    let carry = async move |message: String| {
                        to.lock().await.write_all(format!("{message}\0").as_bytes()).await.unwrap();
                    };
                    if message.contains("Target.getTargetInfo") {
                        host::task::spawn(async move {
                            may_tell.wait_for(|may| *may).await.unwrap();
                            carry(message).await;
                        });
                    } else {
                        carry(message).await;
                    }
                }
            }
        });
        carries.spawn(async move {
            let (mut from, mut said) = (BufReader::new(from), vec![]);
            while from.read_until(0, &mut said).await.is_ok_and(|read| read > 0) {
                said.pop();
                let messages = vec![String::from_utf8(std::mem::take(&mut said)).unwrap()];
                let reply = HostReplyParams { profile: "default".into(), messages };
                client.call::<HostReply>(&reply).await.ok();
            }
        });
        Self { chrome, orders, tells, _carries: carries }
    }

    /// Waits for an order that has this.
    async fn is_told(&mut self, what: &str) {
        let told = async { while !self.orders.recv().await.expect("the app carries").contains(what) {} };
        timeout(PATIENCE, told).await.unwrap_or_else(|_| panic!("{what} is ordered"));
    }
}

#[tokio::test]
async fn the_desktop_app_shows_the_tabs_until_it_leaves() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, thread_id) = (serve(), core.thread(&folder).await.id);
    let typed = Typed { folder: &folder, thread: thread_id };
    let refused = core.refused::<HostAttach>(json!({})).await;
    assert!(refused.message.starts_with("only the desktop app on this machine"), "{}", refused.message);

    let app = App::attach(&core, &folder).await;
    let answer = json!({ "profile": "default", "messages": ["{}"] });
    let refused = core.refused::<HostReply>(answer).await;
    assert!(refused.message.contains("does not host the agent browser"), "{}", refused.message);
    let page = typed.say(&["open", &format!("{site}/around")]).await;
    assert!(page.starts_with("✓ Around\n"), "{page}");
    typed.say(&["click", "-q", &target(&page, "button \"Sign in\"")]).await;
    // A window that the page opens is a view of the app too.
    typed.say(&["click", "-q", "text=Open a window"]).await;
    let shown =
        core.hear::<Changed>(|changed| changed.tabs.iter().any(|tab| tab.active && tab.title == "Second")).await;
    assert_eq!(shown.tabs.len(), 2, "{shown:?}");
    let views: Vec<_> = shown.tabs.iter().filter_map(|tab| tab.view.as_ref()).collect();
    assert!(views.len() == 2 && views[0] != views[1], "{views:?}");

    // Somebody elsewhere has its pictures one by one.
    let asked = json!({ "threadId": thread_id, "maxWidth": 640 });
    assert!(matches!(core.ask::<browser::Stream>(asked.clone()).await, StreamPath::Pull { pull: true }));
    let FrameAnswer::New(picture) = core.ask::<browser::Frame>(asked).await else { panic!("a picture") };
    let wide = typed.say(&["eval", "innerWidth"]).await;
    assert_eq!((picture.page.title.as_str(), picture.page.width.to_string()), ("Second", wide));

    typed.say(&["close"]).await;
    let mut chrome = app.chrome;
    drop(app._carries);
    core.hear::<Changed>(|changed| !changed.live).await;
    chrome.child.kill().await.unwrap();
    chrome.end();
    // The next tab is in a browser of the core, signed in as those of the app were.
    typed.say(&["open", "-q", &format!("{site}/second")]).await;
    let tabs = core.call::<Status>(ThreadParams { thread_id }).await.tabs;
    assert!(tabs.len() == 1 && tabs[0].view.is_none(), "{tabs:?}");
    assert_eq!(typed.say(&["eval", "document.cookie"]).await, "who=Ada");
    core.stop().await;
}

/// Whoever has it opened reads that window next, not the page before it.
#[tokio::test]
async fn a_command_waits_for_the_window_that_a_page_opened() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let mut app = App::attach(&core, &folder).await;
    typed.say(&["open", "-q", &format!("{}/around", serve())]).await;
    app.tells.send_replace(false);
    typed.say(&["click", "-q", "text=Open a window"]).await;
    app.is_told("Target.getTargetInfo").await;
    let asked = json!({ "threadId": typed.thread, "action": { "kind": "status" } });
    let waits = async || core.ask::<browser::Command>(asked.clone()).await.value.unwrap()["blocking"].is_object();
    let (title, ()) = tokio::join!(typed.say(&["get", "title"]), async {
        soon("a command waits for the window", waits).await;
        app.tells.send_replace(true);
    });
    assert_eq!(title, "Second");
    app.chrome.child.kill().await.unwrap();
    core.stop().await;
}

/// What a page left moving costs a processor for no one, in the window of the app as well.
#[tokio::test]
async fn a_view_of_the_app_sleeps_once_nobody_uses_it() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let mut app = App::attach(&core, &folder).await;
    typed.say(&["open", "-q", &format!("{}/naps", serve())]).await;
    app.is_told(r#""frozen""#).await;
    let tabs = core.call::<Status>(ThreadParams { thread_id: typed.thread }).await.tabs;
    core.ask::<browser::Watch>(json!({ "threadId": typed.thread, "tabId": tabs[0].tab_id })).await;
    app.is_told(r#""active""#).await;
    assert_eq!(typed.say(&["eval", "document.title"]).await, "Awake");
    app.chrome.child.kill().await.unwrap();
    core.stop().await;
}

/// Chrome names it by its whole address, as it does the page that says that a server is down.
#[tokio::test]
async fn a_page_without_a_title_has_none() {
    for is_hosted in [false, true] {
        let folder = Folder::new();
        let Some(core) = start(&folder).await else { return };
        let thread_id = core.thread(&folder).await.id;
        let app = if is_hosted { Some(App::attach(&core, &folder).await) } else { None };
        let open = json!({ "kind": "open", "url": format!("{}/bare", serve()), "manual": true });
        core.ask::<browser::Command>(json!({ "threadId": thread_id, "action": open })).await;
        Typed { folder: &folder, thread: thread_id }.say(&["wait", "h1"]).await;
        let tab = async || core.call::<Status>(ThreadParams { thread_id }).await.tabs.remove(0);
        soon("it is named by nothing", async || tab().await.title.is_empty()).await;
        assert_eq!(tab().await.view.is_some(), is_hosted);
        if let Some(mut app) = app {
            app.chrome.child.kill().await.unwrap();
        }
        core.stop().await;
    }
}
