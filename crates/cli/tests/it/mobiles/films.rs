//! The screen of a phone as a film. The test is what scrcpy does on the phone: it calls the core twice, sends pictures
//! on the first line and reads what a finger does on the second.

use super::{PHONE, Sdk, act, on, open};
use crate::{
    core::{Core, Folder, soon},
    devices::paired,
};
use api::{
    ThreadId,
    mobiles::{Clipboard, Close, Film, Input, List, Playing, Stream, Via},
    threads::ThreadParams,
};
use base64::prelude::{BASE64_STANDARD as BASE64, Engine};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

/// What a player has to know first, with the numbers of `avc1.42c01f` in it.
const SETUP: &[u8] = &[0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f];
const SETUP_FLAG: u64 = 1 << 62;
const WHOLE: u64 = 1 << 61;

/// What runs on the phone.
struct Scrcpy {
    film: TcpStream,
    control: TcpStream,
}

impl Scrcpy {
    /// Calls the core, as the server that was started for the nth time does.
    async fn connect(sdk: &Sdk, nth: usize) -> Self {
        let started = || {
            let calls = sdk.calls();
            let starts = calls.iter().filter(|call| call.contains("com.genymobile.scrcpy.Server")).count();
            let port = |call: &String| call.split_once(" tcp:")?.1.parse::<u16>().ok();
            (starts, calls.iter().filter_map(port).collect::<Vec<_>>())
        };
        soon("scrcpy is started", async || started().0 >= nth).await;
        let port = started().1[nth - 1];
        let film = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let control = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        Self { film, control }
    }

    /// The film begins, 144 by 320, with one whole picture.
    async fn begin(&mut self) {
        self.film.write_all(b"h264").await.unwrap();
        self.film
            .write_all(&[&0x8000_0000_u32.to_be_bytes()[..], &144_u32.to_be_bytes(), &320_u32.to_be_bytes()].concat())
            .await
            .unwrap();
        self.send(SETUP_FLAG, SETUP).await;
        self.send(WHOLE, b"whole").await;
    }

    async fn send(&mut self, head: u64, bytes: &[u8]) {
        let size = (bytes.len() as u32).to_be_bytes();
        self.film.write_all(&[&head.to_be_bytes()[..], &size, bytes].concat()).await.unwrap();
    }

    /// What it is told next, so many bytes of it.
    async fn told<const N: usize>(&mut self) -> [u8; N] {
        let mut bytes = [0; N];
        timeout(crate::core::PATIENCE, self.control.read_exact(&mut bytes)).await.expect("it is told").unwrap();
        bytes
    }

    /// Where a finger is: what it does, x, y, and the size of the film it means.
    async fn finger(&mut self) -> (u8, u32, u32, u16, u16) {
        let told = self.told::<32>().await;
        assert_eq!(told[0], 2, "it is a touch");
        let long = |at: usize| u32::from_be_bytes(told[at..at + 4].try_into().unwrap());
        let short = |at: usize| u16::from_be_bytes(told[at..at + 2].try_into().unwrap());
        (told[1], long(10), long(14), short(18), short(20))
    }

    /// A text that its clipboard is to hold: the number to confirm it with, whether it is pasted, and the text.
    async fn copies(&mut self) -> ([u8; 8], bool, String) {
        let told = self.told::<14>().await;
        assert_eq!(told[0], 9, "it is a text for the clipboard");
        let mut text = vec![0; u32::from_be_bytes(told[10..].try_into().unwrap()) as usize];
        self.control.read_exact(&mut text).await.unwrap();
        (told[1..9].try_into().unwrap(), told[9] == 1, String::from_utf8(text).unwrap())
    }

    async fn confirm(&mut self, number: [u8; 8]) {
        self.control.write_all(&[&[1][..], &number].concat()).await.unwrap();
    }

    /// Its film was let go of.
    async fn ends(mut self) {
        let mut rest = vec![];
        let ended = timeout(crate::core::PATIENCE, self.control.read_to_end(&mut rest)).await;
        assert!(ended.is_ok(), "the film goes on");
    }
}

fn film(thread: ThreadId, more: Value) -> Value {
    on(thread, PHONE, more)
}

/// Asks until the film is like this. A panel asks again and again too.
async fn until(core: &Core, thread: ThreadId, state: Playing) -> Film {
    let asked = async || core.ask::<Stream>(film(thread, json!({}))).await;
    soon("the film changes", async || asked().await.state == state).await;
    asked().await
}

async fn begun(folder: &Folder) -> (Sdk, Core, ThreadId) {
    let sdk = Sdk::new(folder);
    sdk.plug_in();
    let core = Core::start_with(folder, sdk.env()).await;
    let thread = core.thread(folder).await.id;
    core.set(json!({ "deviceStream": true })).await;
    open(&core, thread, PHONE).await;
    (sdk, core, thread)
}

#[tokio::test]
async fn nothing_is_filmed_before_the_owner_says_so() {
    let folder = Folder::new();
    let (sdk, mut core, thread) = begun(&folder).await;
    core.set(json!({ "deviceStream": false })).await;
    let off = core.ask::<Stream>(film(thread, json!({}))).await;
    assert!(
        off.state == Playing::Off && off.reason.unwrap().starts_with("the live stream is off: the owner turns it on")
    );
    let copied = core.refused::<Clipboard>(film(thread, json!({}))).await;
    assert!(copied.message.starts_with("the device clipboard needs the live stream: the live stream is off"));
    let drag = act(thread, PHONE, json!({ "kind": "touch", "action": "down", "x": 1, "y": 1 }));
    let drag = core.refused::<Input>(drag).await;
    assert!(drag.message.starts_with("a touch needs the device's live stream (adb input cannot send it): the live"));
    // An agent has a phone before it, and is told how to ask, until it has the stream.
    let hint = "hint: the live stream is off, so a phone gets screenshots and adb input only; to ask for it: \
                boite settings request deviceStream true";
    let listed = super::ran(&mut core, thread, "list").await;
    assert!(listed.contains(hint) && listed.contains("R58M12345 android physical running (Galaxy S23)"), "{listed}");
    core.set(json!({ "deviceStream": true })).await;
    assert!(core.call::<List>(ThreadParams { thread_id: thread }).await.live_stream);
    assert!(!super::ran(&mut core, thread, "list").await.contains("hint:"));
    assert!(!sdk.calls().iter().any(|call| call.contains("reverse")));
    core.stop().await;
}

#[tokio::test]
async fn all_who_watch_a_phone_share_one_film_and_touch_it_there() {
    let folder = Folder::new();
    let (sdk, mut core, thread) = begun(&folder).await;
    let guest = paired(&core).await;
    guest
        .call::<api::threads::Subscribe>(&serde_json::from_value(json!({ "threadId": thread })).unwrap())
        .await
        .unwrap();
    let (starting, mut phone) = tokio::join!(core.ask::<Stream>(film(thread, json!({}))), async {
        let mut phone = Scrcpy::connect(&sdk, 1).await;
        phone.begin().await;
        phone
    });
    assert!(matches!(starting.state, Playing::Live | Playing::Starting));
    let live = until(&core, thread, Playing::Live).await;
    let picture = live.picture.unwrap();
    assert_eq!((&*picture.codec, picture.size.width, picture.size.height), ("avc1.42c01f", 144, 320));
    assert_eq!((picture.screen.width, picture.screen.height), (1080, 2400));
    let whole = &live.chunks[0];
    assert!(whole.key && BASE64.decode(&whole.base64).unwrap() == [SETUP, b"whole"].concat(), "it plays by itself");
    soon("nobody else can call", async || sdk.calls().iter().any(|call| call.contains("reverse --remove"))).await;

    // Another who watches has the same one, and each is told only what is new.
    let asked = serde_json::from_value(film(thread, json!({}))).unwrap();
    assert_eq!(guest.call::<Stream>(&asked).await.unwrap().picture.unwrap().id, picture.id);
    phone.send(100_000, b"next").await;
    let after = json!({ "after": { "id": picture.id, "seq": whole.seq } });
    let next = core.ask::<Stream>(film(thread, after)).await;
    assert!(next.chunks.len() == 1 && !next.chunks[0].key && next.chunks[0].pts == 100_000, "{next:?}");

    assert_eq!(touch(&core, thread, json!({ "kind": "tap", "x": 540, "y": 1200 })).await, Via::Stream);
    assert_eq!(phone.finger().await, (0, 72, 160, 144, 320));
    assert_eq!(phone.finger().await, (1, 72, 160, 144, 320));
    // A finger that slides off the screen stays at its edge.
    touch(&core, thread, json!({ "kind": "touch", "action": "move", "x": 5000, "y": 0 })).await;
    assert_eq!(phone.finger().await, (2, 143, 0, 144, 320));
    let mut swiped: Vec<(u8, u32, u32, u16, u16)> = vec![];
    let swipe =
        json!({ "kind": "swipe", "from": { "x": 540, "y": 2000 }, "to": { "x": 540, "y": 400 }, "durationMs": 50 });
    touch(&core, thread, swipe).await;
    while swiped.last().is_none_or(|(action, ..)| *action != 1) {
        swiped.push(phone.finger().await);
    }
    assert!(swiped[0] == (0, 72, 267, 144, 320) && swiped.last() == Some(&(1, 72, 53, 144, 320)), "{swiped:?}");
    assert!(swiped.len() > 2, "it moves on the way");
    touch(&core, thread, json!({ "kind": "scroll", "x": 540, "y": 1200, "dx": 0, "dy": 2 })).await;
    let wheel = phone.told::<21>().await;
    assert_eq!((wheel[0], i16::from_be_bytes([wheel[15], wheel[16]])), (3, -4096));
    let typed = super::ran(&mut core, thread, "type hello").await;
    assert!(typed.contains("ok: text on R58M12345 (live stream)"), "{typed}");
    assert_eq!(phone.told::<10>().await, *b"\x01\0\0\0\x05hello");

    // A keyboard has no such letters: they are pasted, once the phone says that it has them.
    let paste = act(thread, PHONE, json!({ "kind": "text", "text": "héllo 👋" }));
    let (sent, ()) = tokio::join!(core.ask::<Input>(paste), async {
        let (number, is_pasted, text) = phone.copies().await;
        assert!(is_pasted && text == "héllo 👋");
        phone.confirm(number).await;
    });
    assert_eq!(sent.via, Via::Stream);
    let (copied, ()) = tokio::join!(core.ask::<Clipboard>(film(thread, json!({ "copy": "copy" }))), async {
        assert_eq!(phone.told::<2>().await, [8, 1]);
        phone.control.write_all(b"\0\0\0\0\x06copi\xc3\xa9").await.unwrap();
    });
    assert_eq!(copied.text, "copié");

    // It ends once nobody has asked for more for a while, and a touch goes through `adb` again.
    phone.ends().await;
    soon("the film is over", async || touch(&core, thread, json!({ "kind": "tap", "x": 1, "y": 2 })).await == Via::Adb)
        .await;
    core.stop().await;
}

/// Where a touch went.
async fn touch(core: &Core, thread: ThreadId, input: Value) -> Via {
    core.ask::<Input>(act(thread, PHONE, input)).await.via
}

/// A film belongs to nobody but those who watch: whatever ends what shows it ends it.
#[tokio::test]
async fn a_film_ends_with_what_shows_it() {
    let folder = Folder::new();
    let (sdk, core, thread) = begun(&folder).await;
    let play = async |nth| {
        let (_, phone) = tokio::join!(core.ask::<Stream>(film(thread, json!({}))), async {
            let mut phone = Scrcpy::connect(&sdk, nth).await;
            phone.begin().await;
            phone
        });
        until(&core, thread, Playing::Live).await;
        phone
    };
    let closed = play(1).await;
    core.ask::<Close>(film(thread, json!({}))).await;
    closed.ends().await;

    open(&core, thread, PHONE).await;
    let off = play(2).await;
    core.set(json!({ "deviceStream": false })).await;
    off.ends().await;
    assert_eq!(core.ask::<Stream>(film(thread, json!({}))).await.state, Playing::Off);
    core.set(json!({ "deviceStream": true })).await;

    let unplugged = play(3).await;
    sdk.remove(&format!("on/{PHONE}"));
    drop(unplugged);
    let failed = until(&core, thread, Playing::Failed).await;
    // `adb` may begin once the phone is gone already, on a slow machine: it says so in other words.
    let why = failed.reason.unwrap();
    assert!(["device offline", "not found"].iter().any(|said| why.contains(said)), "{why}");

    // The failure is told for a while, unless the phone is closed and shown again.
    sdk.plug_in();
    core.ask::<Close>(film(thread, json!({}))).await;
    open(&core, thread, PHONE).await;
    let last = play(4).await;
    let count = |what: &str| sdk.calls().iter().filter(|call| call.contains(what)).count();
    soon("none of the four leads here any more", async || count("reverse --remove") == 4).await;
    core.stop().await;
    last.ends().await;
    assert_eq!(count(" tcp:"), 4, "{:#?}", sdk.calls());
}

#[tokio::test]
async fn a_film_that_begins_later_than_one_question_waits_is_not_given_up() {
    let folder = Folder::new();
    let (sdk, core, thread) = begun(&folder).await;
    for _ in 0..2 {
        assert_eq!(core.ask::<Stream>(film(thread, json!({}))).await.state, Playing::Starting);
    }
    let mut phone = Scrcpy::connect(&sdk, 1).await;
    phone.begin().await;
    until(&core, thread, Playing::Live).await;
    assert_eq!(sdk.calls().iter().filter(|call| call.contains(" tcp:")).count(), 1, "it is the first one");
    core.stop().await;
}

#[tokio::test]
async fn a_phone_that_cannot_film_says_why_and_is_touched_through_adb() {
    let folder = Folder::new();
    let (sdk, core, thread) = begun(&folder).await;
    sdk.write("broken", "[server] ERROR: Could not create video encoder\n");
    let failed = until(&core, thread, Playing::Failed).await;
    let why = "the scrcpy server exited with code 1: [server] ERROR: Could not create video encoder";
    assert_eq!(failed.reason.as_deref(), Some(why));
    soon("nothing leads here", async || sdk.calls().iter().any(|call| call.contains("reverse --remove"))).await;
    let tap = act(thread, PHONE, json!({ "kind": "tap", "x": 3, "y": 4 }));
    assert_eq!(core.ask::<Input>(tap).await.via, Via::Adb);
    let text = act(thread, PHONE, json!({ "kind": "text", "text": "ça" }));
    let text = core.refused::<Input>(text).await;
    assert!(text.message.ends_with("show the device in the Device panel to start it"), "{text:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_text_that_a_phone_did_not_confirm_is_not_said_to_be_there() {
    let folder = Folder::new();
    let (sdk, core, thread) = begun(&folder).await;
    let (_, mut phone) = tokio::join!(core.ask::<Stream>(film(thread, json!({}))), async {
        let mut phone = Scrcpy::connect(&sdk, 1).await;
        phone.begin().await;
        phone
    });
    until(&core, thread, Playing::Live).await;
    let text = act(thread, PHONE, json!({ "kind": "text", "text": "café" }));
    let (refused, ()) = tokio::join!(core.refused::<Input>(text), async {
        assert_eq!(phone.copies().await.2, "café");
        core.ask::<Close>(film(thread, json!({}))).await;
    });
    assert_eq!(refused.message, "the live stream of Galaxy S23 ended before its clipboard was set");
    core.stop().await;
}
