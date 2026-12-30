//! A tab as a person sees it in the panel, and acts in it.

use super::{pages::serve, start};
use crate::core::{Core, Folder, PATIENCE};
use api::{
    ThreadId,
    browser::{self, Command as Act, CommandParams, Reply},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{pin::pin, time::Duration};
use tokio::{
    net::TcpStream as Tcp,
    time::{sleep, timeout},
};
use yawc::{Frame, OpCode, Options, WebSocket};

/// A tab as the panel of a person shows it.
pub struct Panel<'a> {
    core: &'a Core,
    thread: ThreadId,
    socket: WebSocket<Tcp>,
    page: browser::Page,
}

impl<'a> Panel<'a> {
    pub async fn open(core: &'a Core, thread_id: ThreadId, width: u32) -> Self {
        let asked = json!({ "threadId": thread_id, "maxWidth": width });
        let path = match core.ask::<browser::Stream>(asked).await {
            browser::StreamPath::Open { path } => path,
            browser::StreamPath::Pull { .. } => panic!("a tab of ours has a stream"),
        };
        let host = core.url.trim_start_matches("http://");
        let stream = Tcp::connect(host).await.unwrap();
        let address = format!("ws://{host}{path}").parse().unwrap();
        let mut socket = WebSocket::handshake(address, stream, Options::default()).await.unwrap();
        let Some(Ok(told)) = Self::next(&mut socket).await else { panic!("a page comes before its pictures") };
        let mut panel = Self { core, thread: thread_id, socket, page: told };
        panel.picture().await;
        panel
    }

    /// The next thing the core says: a page, or a picture. `None` is the end, with its code.
    async fn next(socket: &mut WebSocket<Tcp>) -> Option<Result<browser::Page, Vec<u8>>> {
        loop {
            let frame = timeout(PATIENCE, socket.next()).await.expect("the core says something")?;
            match frame.opcode() {
                OpCode::Text => {
                    let told: browser::StreamTold = serde_json::from_slice(frame.payload()).unwrap();
                    let browser::StreamTold::Page { page } = told;
                    return Some(Ok(page));
                }
                OpCode::Binary => return Some(Err(frame.payload().to_vec())),
                OpCode::Close => return None,
                _ => {}
            }
        }
    }

    /// Waits for the next picture, and takes it.
    async fn picture(&mut self) -> Vec<u8> {
        let taken = async {
            loop {
                match Self::next(&mut self.socket).await.expect("the tab is open") {
                    Ok(page) => self.page = page,
                    Err(jpeg) => {
                        self.socket.send(Frame::text(r#"{"type":"ack"}"#)).await.unwrap();
                        assert!(jpeg.starts_with(b"\xff\xd8"));
                        return jpeg;
                    }
                }
            }
        };
        timeout(PATIENCE, taken).await.expect("a picture comes")
    }

    pub async fn until(&mut self, met: impl Fn(&browser::Page) -> bool) {
        let told = async {
            while !met(&self.page) {
                match Self::next(&mut self.socket).await.expect("the tab is open") {
                    Ok(page) => self.page = page,
                    Err(_) => self.socket.send(Frame::text(r#"{"type":"ack"}"#)).await.unwrap(),
                }
            }
        };
        let told = timeout(PATIENCE, told).await;
        assert!(told.is_ok(), "it is still told of {:?}", self.page);
    }

    async fn try_input(&self, id: &str, mut input: Value) -> Result<browser::InputAnswer, String> {
        if input["kind"] == "tap" || input["kind"] == "choose" {
            (input["width"], input["height"]) = (self.page.width.into(), self.page.height.into());
        }
        let params = json!({ "threadId": self.thread, "frameId": id, "input": input });
        let params = serde_json::from_value(params).unwrap();
        self.core.client.call::<browser::Input>(&params).await.map_err(|problem| problem.message)
    }

    pub async fn input(&self, input: Value) -> browser::InputAnswer {
        self.try_input(&self.page.id, input).await.unwrap()
    }
}

async fn act(core: &Core, thread_id: ThreadId, action: Value) -> Result<Reply, String> {
    let params = CommandParams {
        thread_id,
        tab_id: None,
        script: None,
        action: serde_json::from_value(action).unwrap(),
        boiteos: None,
    };
    core.client.call::<Act>(&params).await.map_err(|problem| problem.message)
}

#[tokio::test]
async fn a_person_watches_a_tab_and_acts_in_it() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, thread) = (serve(), core.thread(&folder).await.id);
    act(&core, thread, json!({ "kind": "open", "url": format!("{site}/live") })).await.unwrap();
    // The window of Chrome has borders on some systems.
    let wide = act(&core, thread, json!({ "kind": "evaluate", "expression": "innerWidth" })).await.unwrap().value;
    let mut panel = Panel::open(&core, thread, 640).await;
    let first = panel.page.clone();
    assert_eq!((first.title.as_str(), Some(first.width.into()), first.sizing), ("Live", wide, browser::Sizing::Free));

    panel.input(json!({ "kind": "tap", "x": 0.2, "y": 0.5 })).await;
    panel.picture().await;
    panel.until(|page| page.title == "Clicked").await;
    panel.input(json!({ "kind": "tap", "x": 0.7, "y": 0.1 })).await;
    panel.input(json!({ "kind": "text", "text": "héllo" })).await;
    panel.input(json!({ "kind": "select-all" })).await;
    let selected = json!({ "threadId": thread, "frameId": panel.page.id });
    let selected = core.ask::<browser::Selection>(selected).await;
    assert_eq!(selected.text, "héllo");
    // Chrome opens a list in a window of its own, so the panel draws it.
    let list = panel.input(json!({ "kind": "tap", "x": 0.7, "y": 0.5 })).await.picker.unwrap();
    assert_eq!((list.selected, list.options[1].label.as_str()), (0, "Two"));
    panel.input(json!({ "kind": "choose", "x": 0.7, "y": 0.5, "index": 1, "label": "Two" })).await;
    let chosen = act(&core, thread, json!({ "kind": "get", "what": "value", "selector": "select" })).await.unwrap();
    assert_eq!(chosen.value, Some("Two".into()));

    // The agent keeps its hands off a page that a person uses.
    let refused = act(&core, thread, json!({ "kind": "press", "key": "a" })).await.unwrap_err();
    assert!(refused.contains("the user is using browser tab"), "{refused}");

    panel.input(json!({ "kind": "viewport", "width": 500, "height": 700, "fit": true })).await;
    panel.until(|page| page.width == 500).await;
    assert_eq!((panel.page.height, panel.page.sizing), (700, browser::Sizing::Fit));
    let asked = |after: Option<&str>| {
        serde_json::from_value(json!({ "threadId": thread, "maxWidth": 320, "after": after })).unwrap()
    };
    // The interface waits and asks again when it reads that this is too early.
    let (first, again) = (asked(None), asked(None));
    let (one, early) =
        tokio::join!(core.client.call::<browser::Frame>(&first), core.client.call::<browser::Frame>(&again));
    let one = match one {
        Ok(browser::FrameAnswer::New(one)) => one,
        Ok(browser::FrameAnswer::Same { .. }) => panic!("the first picture is new"),
        Err(problem) => panic!("who asks first has a picture: {}", problem.message),
    };
    let Err(early) = early else { panic!("who asks again at once waits") };
    assert!(early.message.contains("wait before requesting"), "{}", early.message);
    // The page may still draw itself at its new size. Once it is at rest, nothing comes again.
    let mut last = one.page.id;
    let rests = async {
        loop {
            sleep(Duration::from_millis(130)).await;
            match core.call::<browser::Frame>(asked(Some(&last))).await {
                browser::FrameAnswer::New(next) => last = next.page.id,
                browser::FrameAnswer::Same { id, .. } => break assert_eq!(id, last),
            }
        }
    };
    timeout(PATIENCE, rests).await.expect("a page at rest has no new picture");

    let old = panel.page.id.clone();
    panel.input(json!({ "kind": "navigate", "url": format!("{site}/second") })).await;
    panel.until(|page| page.title == "Second").await;
    let refused = panel.try_input(&old, json!({ "kind": "tap", "x": 0.1, "y": 0.1 })).await.unwrap_err();
    assert!(refused.contains("before interacting"), "{refused}");
    // An address counts however old the page is that shows while somebody types it.
    panel.try_input(&old, json!({ "kind": "navigate", "url": format!("{site}/live") })).await.unwrap();
    panel.until(|page| page.title == "Live").await;
    act(&core, thread, json!({ "kind": "close", "manual": true })).await.unwrap();
    let ends = async { while Panel::next(&mut panel.socket).await.is_some() {} };
    timeout(PATIENCE, ends).await.expect("the pictures end with the tab");
    core.stop().await;
}

/// It asks for its pictures again whenever the link was cut, and after each answer of the agent.
#[tokio::test]
async fn a_page_takes_what_is_done_in_it_after_the_panel_came_again() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    act(&core, thread, json!({ "kind": "open", "url": format!("{}/live", serve()) })).await.unwrap();
    let mut panel = Panel::open(&core, thread, 640).await;
    panel.input(json!({ "kind": "tap", "x": 0.2, "y": 0.5 })).await;
    panel.until(|page| page.title == "Clicked").await;
    // What is done in the page of before is refused from then on.
    sleep(Duration::from_millis(5500)).await;
    let mut again = Panel::open(&core, thread, 640).await;
    again.until(|page| page.title == "Clicked").await;
    again.input(json!({ "kind": "tap", "x": 0.7, "y": 0.1 })).await;
    again.input(json!({ "kind": "text", "text": "typed" })).await;
    let written = act(&core, thread, json!({ "kind": "get", "what": "value", "selector": "input" })).await.unwrap();
    assert_eq!(written.value, Some("typed".into()));
    core.stop().await;
}

/// A page that went elsewhere draws nothing when it looks the same, and what is done in the picture from before is refused.
#[tokio::test]
async fn a_page_that_goes_elsewhere_and_looks_the_same_takes_the_next_click() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    act(&core, thread, json!({ "kind": "open", "url": format!("{}/still", serve()) })).await.unwrap();
    let mut panel = Panel::open(&core, thread, 640).await;
    for (title, place) in [("Still on", "1"), ("Still on on", "2")] {
        panel.input(json!({ "kind": "tap", "x": 0.2, "y": 0.5 })).await;
        // The name of a page says which place of its document it is.
        panel.until(|page| page.title == title && page.id.split('/').nth(2) == Some(place)).await;
    }
    core.stop().await;
}

/// The page draws nothing by itself: a panel is shown each size all the same.
#[tokio::test]
async fn a_page_at_rest_is_shown_at_each_size_it_is_given() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    act(&core, thread, json!({ "kind": "open", "url": format!("{}/second", serve()) })).await.unwrap();
    let mut panel = Panel::open(&core, thread, 640).await;
    panel.input(json!({ "kind": "viewport", "width": 500, "height": 700, "fit": true })).await;
    panel.until(|page| (page.width, page.sizing) == (500, browser::Sizing::Fit)).await;
    for _ in 0..4 {
        // The agent sees it as a telephone does, then gives it back to the panel.
        let told = act(&core, thread, json!({ "kind": "preset", "preset": "iphone-15-pro" })).await.unwrap().value;
        assert_eq!(told, Some(json!({ "ok": true, "width": 393, "height": 852 })));
        panel.until(|page| (page.width, page.sizing) == (393, browser::Sizing::Pinned)).await;
        act(&core, thread, json!({ "kind": "reset-viewport" })).await.unwrap();
        panel.until(|page| (page.width, page.sizing) == (500, browser::Sizing::Free)).await;
    }
    core.stop().await;
}

/// Its page is opened again in another browser, which takes a while.
#[tokio::test]
async fn a_size_chosen_while_a_tab_changes_its_profile_is_the_one_it_has() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    act(&core, thread, json!({ "kind": "open", "url": format!("{}/slow", serve()) })).await.unwrap();
    let panel = Panel::open(&core, thread, 640).await;
    let (mut width, moves) = (400, json!({ "kind": "profile-switch", "profile": "private" }));
    {
        let mut moves = pin!(act(&core, thread, moves));
        while timeout(Duration::from_millis(20), &mut moves).await.map(Result::unwrap).is_err() {
            width += 1;
            panel.input(json!({ "kind": "viewport", "width": width, "height": 700 })).await;
        }
    }
    let mut panel = Panel::open(&core, thread, 640).await;
    panel.until(|page| (page.width, page.sizing) == (width, browser::Sizing::Pinned)).await;
    let seen = act(&core, thread, json!({ "kind": "evaluate", "expression": "innerWidth" })).await.unwrap().value;
    assert_eq!(seen, Some(json!(width)));
    core.stop().await;
}

/// Or it would show the last picture of the page for ever.
#[cfg(unix)]
#[tokio::test]
async fn a_panel_comes_again_to_a_page_whose_process_was_killed() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    act(&core, thread, json!({ "kind": "open", "url": format!("{}/second", serve()) })).await.unwrap();
    let mut panel = Panel::open(&core, thread, 640).await;
    let pages: Vec<_> = super::programs(&folder, "--type=renderer").iter().map(ToString::to_string).collect();
    assert!(!pages.is_empty(), "a page has a process");
    // A spare one may have ended by itself since.
    std::process::Command::new("kill").arg("-9").args(pages).status().unwrap();
    let ends = async {
        loop {
            let frame = panel.socket.next().await.expect("it says why it ends");
            if frame.opcode() == OpCode::Close {
                break frame.close_code().map(u16::from);
            }
        }
    };
    assert_eq!(timeout(PATIENCE, ends).await.expect("the pictures end"), Some(1012));
    assert_eq!(Panel::open(&core, thread, 640).await.page.title, "Second");
    core.stop().await;
}

/// What the head of a JPEG says of its width.
fn width_of(jpeg: &[u8]) -> u16 {
    let mut at = 2;
    loop {
        let marker = jpeg[at + 1];
        if (0xc0..=0xc2).contains(&marker) {
            return u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]);
        }
        at += 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
    }
}

#[tokio::test]
async fn a_wide_page_is_drawn_smaller_while_it_scrolls() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let thread = core.thread(&folder).await.id;
    act(&core, thread, json!({ "kind": "open", "url": format!("{}/long", serve()) })).await.unwrap();
    act(&core, thread, json!({ "kind": "resize", "width": 1920, "height": 1080 })).await.unwrap();
    let mut panel = Panel::open(&core, thread, 1920).await;
    let scrolls = async {
        let mut widths = vec![];
        for _ in 0..30 {
            panel.input(json!({ "kind": "scroll", "x": 0, "y": 40 })).await;
            widths.push(width_of(&panel.picture().await));
            // Its size is still that of the page.
            assert_eq!(panel.page.width, 1920);
        }
        // A machine that draws fewer than some ten a second gives none that is smaller.
        let is_known = |width: &u16| *width == 1920 || *width == 960;
        assert!(widths.iter().all(is_known), "{widths:?}");
        // Once it rests it is sharp again.
        while widths.last() != Some(&1920) {
            widths.push(width_of(&panel.picture().await));
        }
    };
    timeout(PATIENCE, scrolls).await.expect("it rests sharp");
    core.stop().await;
}
