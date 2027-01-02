//! The screen that an agent's program has on BoiteOS, which its person watches and takes the mouse of. The test is the
//! system: it says which screens there are, films one when it is asked to, and hears what the person does.

use crate::{
    core::{Core, Folder, PATIENCE, soon},
    devices::paired,
};
use api::{
    ThreadId,
    screens::{Changed, Film, Input, List, Playing, Release, Stream, Take},
    threads::{Subscribe, ThreadParams},
};
use base64::prelude::{BASE64_STANDARD as BASE64, Engine};
use client::Client;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    time::timeout,
};

/// What a player has to know first, with the numbers of `avc1.42c01f` in it, and a picture that is none.
const WHOLE: &[u8] = &[0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0, 0, 0, 1, 0x65, 9];
/// A key that goes up without having been down: somebody is there.
const THERE: &str = r#"{"input":{"kind":"key","key":"Shift_L","down":false}}"#;

struct System(UnixListener);

/// A connection of the core.
struct Line(BufReader<UnixStream>);

impl System {
    /// A core that runs on it, with a conversation.
    async fn with_core(folder: &Folder) -> (Self, Line, Core, ThreadId) {
        let socket = folder.path().join("agents.sock");
        let system = Self(UnixListener::bind(&socket).unwrap());
        let env = [("BOITEOS_AGENTS_SOCKET", &*socket.to_string_lossy()), ("BOITE_ROOT_REQUESTS", "1")];
        let core = Core::start_with(folder, env.map(|(name, value)| (name, value.to_string()))).await;
        let watch = system.watched().await;
        let thread = core.thread(folder).await.id;
        core.ask::<Subscribe>(json!({ "threadId": thread })).await;
        (system, watch, core, thread)
    }

    /// Meets the core where it asks for this, and refuses whatever else it asks for meanwhile.
    async fn meets(&self, wanted: impl Fn(&Value) -> bool) -> (Value, Line) {
        loop {
            let met = timeout(PATIENCE, self.0.accept()).await.expect("the core calls").unwrap();
            let mut line = Line(BufReader::new(met.0));
            let asked = line.hears().await;
            if wanted(&asked) {
                return (asked, line);
            }
            line.says(json!({ "error": "unknown op" })).await;
        }
    }

    async fn watched(&self) -> Line {
        let (_, mut line) = self.meets(|asked| *asked == json!({ "op": "screen", "screen": { "do": "watch" } })).await;
        line.says(json!({ "watching": { "v": 1 } })).await;
        line
    }

    async fn viewed(&self, id: &str) -> Line {
        let (asked, line) = self.meets(|asked| asked["screen"]["do"] == "view").await;
        let view = json!({ "do": "view", "id": id, "max_fps": 24, "max_side": 1280 });
        assert_eq!(asked, json!({ "op": "screen", "screen": view }));
        line
    }

    /// Its film has begun, half as large as the screen.
    async fn films(&self, id: &str) -> Line {
        let mut view = self.viewed(id).await;
        view.begins("h264").await;
        view.shows(true, WHOLE).await;
        view
    }
}

impl Line {
    async fn hears(&mut self) -> Value {
        let mut line = String::new();
        timeout(PATIENCE, self.0.read_line(&mut line)).await.expect("the core says something").unwrap();
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("the core left: {line:?}"))
    }

    async fn says(&mut self, line: Value) {
        self.0.get_mut().write_all(format!("{line}\n").as_bytes()).await.unwrap();
    }

    async fn lists(&mut self, screens: &[(&str, Value, bool)]) {
        let screens = screens.iter().enumerate().map(|(at, (id, thread, held))| {
            json!({ "id": id, "thread": "box", "boite_thread": thread, "name": "play", "title": "./game", "width": 640,
                "height": 360, "since_ms": 1000 - at, "held": held })
        });
        self.says(json!({ "screens": screens.collect::<Vec<_>>() })).await;
    }

    async fn begins(&mut self, codec: &str) {
        let viewing = json!({ "v": 1, "codec": codec, "width": 320, "height": 180, "screen_width": 640,
            "screen_height": 360 });
        self.says(json!({ "viewing": viewing })).await;
    }

    async fn shows(&mut self, key: bool, picture: &[u8]) {
        self.says(json!({ "frame": { "seq": 1, "key": key, "pts_us": 7, "bytes": picture.len() } })).await;
        self.0.get_mut().write_all(picture).await.unwrap();
    }

    /// The core let go of it.
    async fn ends(mut self) {
        let mut rest = String::new();
        timeout(PATIENCE, self.0.read_to_string(&mut rest)).await.expect("the core hangs up").unwrap();
        assert_eq!(rest, "");
    }
}

fn on(thread: ThreadId, id: &str, more: Value) -> Value {
    let mut all = json!({ "threadId": thread, "screenId": id });
    all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    all
}

/// Asks until the film is like this, as a panel does.
async fn until(core: &Core, asked: Value, state: Playing) -> Film {
    soon("the film changes", async || core.ask::<Stream>(asked.clone()).await.state == state).await;
    core.ask::<Stream>(asked).await
}

/// Watches for as long as `work` takes, as a panel that stays open.
async fn watching<T>(client: &Client, thread: ThreadId, work: impl Future<Output = T>) -> T {
    let asked = serde_json::from_value(on(thread, "a:1", json!({}))).unwrap();
    let looks = async {
        loop {
            client.call::<Stream>(&asked).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        done = work => done,
        () = looks => unreachable!(),
    }
}

#[tokio::test]
async fn a_screen_is_filmed_once_for_all_who_watch_it_and_only_then() {
    let folder = Folder::new();
    let (system, mut watch, mut core, thread) = System::with_core(&folder).await;
    let other = core.thread(&folder).await.id;
    // That of another conversation, one of nobody's and one that makes no sense are none of this one's.
    watch.lists(&[("b:2", json!(other), false), ("c", Value::Null, false), ("no id", json!(thread), false)]).await;
    watch.lists(&[("b:2", json!(other), false), ("a:1", json!(thread), false)]).await;
    let told = core.hear::<Changed>(|it| it.thread_id == thread).await.screens;
    let [screen] = &told[..] else { panic!("{told:?}") };
    assert_eq!((screen.id.as_str(), &*screen.title, screen.width, &screen.hand), ("a:1", "./game", 640, &None));
    assert_eq!(core.call::<List>(ThreadParams { thread_id: thread }).await.screens, told);
    let filmed = timeout(Duration::from_millis(200), system.viewed("a:1")).await;
    assert!(filmed.is_err(), "nobody looks yet");

    let asked = on(thread, "a:1", json!({}));
    let (_, mut view) = tokio::join!(core.ask::<Stream>(asked.clone()), system.films("a:1"));
    let live = until(&core, asked.clone(), Playing::Live).await;
    let picture = live.picture.unwrap();
    assert_eq!((&*picture.codec, picture.size.width, picture.screen.width), ("avc1.42c01f", 320, 640));
    assert!(live.chunks[0].key && BASE64.decode(&live.chunks[0].base64).unwrap() == WHOLE);

    // A phone that watches as well has the same film, and each is told only what is new.
    let phone = paired(&core).await;
    phone.call::<Subscribe>(&serde_json::from_value(json!({ "threadId": thread })).unwrap()).await.unwrap();
    let same = phone.call::<Stream>(&serde_json::from_value(asked.clone()).unwrap()).await.unwrap();
    assert_eq!(same.picture.unwrap().id, picture.id);
    view.shows(false, b"next").await;
    let after = json!({ "after": { "id": picture.id, "seq": live.chunks[0].seq } });
    let next = core.ask::<Stream>(on(thread, "a:1", after)).await;
    assert!(next.chunks.len() == 1 && BASE64.decode(&next.chunks[0].base64).unwrap() == b"next", "{next:?}");

    // No other conversation has it.
    let elsewhere = on(other, "a:1", json!({}));
    assert_eq!(core.ask::<Stream>(elsewhere.clone()).await.state, Playing::Ended);
    assert!(core.refused::<Take>(elsewhere).await.message.starts_with("this screen shows nothing yet"));

    view.ends().await;
    let (_, view) = tokio::join!(core.ask::<Stream>(asked.clone()), system.films("a:1"));
    until(&core, asked, Playing::Live).await;
    core.stop().await;
    view.ends().await;
}

#[tokio::test]
async fn whoever_has_the_hand_lets_go_of_every_key_when_it_goes() {
    let folder = Folder::new();
    let (system, mut watch, mut core, thread) = System::with_core(&folder).await;
    watch.lists(&[("a:1", json!(thread), false)]).await;
    core.hear::<Changed>(|it| !it.screens.is_empty()).await;
    let asked = on(thread, "a:1", json!({}));
    let (_, mut view) = tokio::join!(core.ask::<Stream>(asked.clone()), system.films("a:1"));
    until(&core, asked.clone(), Playing::Live).await;
    let there: Value = serde_json::from_str(THERE).unwrap();
    let with = |hand: &str, inputs: Value| on(thread, "a:1", json!({ "hand": hand, "inputs": inputs }));

    let nobody = core.refused::<Input>(with("x", json!([{ "kind": "move", "x": 1, "y": 2 }]))).await.message;
    assert_eq!(nobody, "the mouse and the keyboard of this screen are not yours any more");
    let mine = core.ask::<Take>(asked.clone()).await.hand;
    assert_eq!(view.hears().await, there);
    assert_eq!(core.hear::<Changed>(|_| true).await.screens[0].hand.as_ref(), Some(&mine));
    let held = json!([
        { "kind": "key", "key": "w", "down": true },
        { "kind": "key", "key": "Shift_L", "down": true },
        { "kind": "key", "key": "Shift_L", "down": false },
        { "kind": "button", "button": 3, "down": true, "x": 10, "y": 20 },
        { "kind": "move", "x": 30, "y": 40 },
        { "kind": "scroll", "x": 30, "y": 40, "dx": 0, "dy": 1 },
        { "kind": "text", "text": "swordfish" },
    ]);
    core.ask::<Input>(with(&mine, held.clone())).await;
    for act in held.as_array().unwrap() {
        assert_eq!(view.hears().await, json!({ "input": act }));
    }
    let wrong = core.refused::<Input>(with(&mine, json!([{ "kind": "key", "key": "sword fish", "down": true }]))).await;
    assert_eq!(wrong.message, "key needs the X11 name of a key or one character");
    view.says(json!({ "refused": { "why": "no key is called swordfish" } })).await;

    // A phone takes it: what the first one held goes up, and it has nothing more to say.
    let phone = paired(&core).await;
    phone.call::<Subscribe>(&serde_json::from_value(json!({ "threadId": thread })).unwrap()).await.unwrap();
    let theirs = phone.call::<Take>(&serde_json::from_value(asked.clone()).unwrap()).await.unwrap().hand;
    assert_eq!(view.hears().await, json!({ "input": { "kind": "key", "key": "w", "down": false } }));
    let up = json!({ "input": { "kind": "button", "button": 3, "down": false, "x": 30, "y": 40 } });
    assert_eq!((view.hears().await, view.hears().await), (up, there.clone()));
    core.refused::<Input>(with(&mine, held)).await;
    core.ask::<Release>(on(thread, "a:1", json!({ "hand": mine }))).await;
    // Everybody is told which hand has it, and only the one who took it has a use for that.
    let other = core.refused::<Input>(with(&theirs, json!([{ "kind": "move", "x": 1, "y": 2 }]))).await.message;
    assert_eq!(other, nobody);
    core.ask::<Release>(on(thread, "a:1", json!({ "hand": theirs }))).await;
    let down = with(&theirs, json!([{ "kind": "key", "key": "space", "down": true }]));
    phone.call::<Input>(&serde_json::from_value(down).unwrap()).await.unwrap();
    assert_eq!(view.hears().await["input"]["key"], "space");
    drop(phone);
    assert_eq!(view.hears().await, json!({ "input": { "kind": "key", "key": "space", "down": false } }));
    assert_eq!(view.hears().await, json!({ "release": true }));
    core.hear::<Changed>(|it| it.screens[0].hand.is_none()).await;

    // One who watches no more has it no more, even if somebody else watches.
    let (other, _) = core.another().await;
    let left = core.ask::<Take>(asked.clone()).await.hand;
    watching(&other, thread, async {
        assert_eq!(view.hears().await, there);
        assert_eq!(view.hears().await, json!({ "release": true }));
    })
    .await;
    core.refused::<Input>(with(&left, json!([{ "kind": "move", "x": 1, "y": 2 }]))).await;
    core.stop().await;
    assert!(!is_written(&folder.data(), b"swordfish"), "what was typed is kept somewhere");
}

/// Whether a file under there has these words.
fn is_written(place: &Path, words: &[u8]) -> bool {
    fs::read_dir(place).unwrap().map(|entry| entry.unwrap().path()).any(|path| {
        if path.is_dir() {
            return is_written(&path, words);
        }
        fs::read(&path).is_ok_and(|bytes| bytes.windows(words.len()).any(|some| some == words))
    })
}

#[tokio::test]
async fn the_system_takes_back_a_hand_that_rests_for_long() {
    let folder = Folder::new();
    let (system, mut watch, mut core, thread) = System::with_core(&folder).await;
    watch.lists(&[("a:1", json!(thread), false)]).await;
    core.hear::<Changed>(|it| !it.screens.is_empty()).await;
    let asked = on(thread, "a:1", json!({}));
    let (_, _view) = tokio::join!(core.ask::<Stream>(asked.clone()), system.films("a:1"));
    until(&core, asked.clone(), Playing::Live).await;
    core.ask::<Take>(asked.clone()).await;
    let (other, _) = core.another().await;
    watching(&other, thread, async {
        watch.lists(&[("a:1", json!(thread), true)]).await;
        // What it says right after may be from before.
        watch.lists(&[("a:1", json!(thread), false)]).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(core.call::<List>(ThreadParams { thread_id: thread }).await.screens[0].hand.is_some());
        watch.lists(&[("a:1", json!(thread), true)]).await;
        core.ask::<Stream>(asked.clone()).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        watch.lists(&[("a:1", json!(thread), false)]).await;
        core.hear::<Changed>(|it| it.screens[0].hand.is_none()).await;
    })
    .await;
    core.stop().await;
}

#[tokio::test]
async fn a_program_that_ends_leaves_its_place_to_the_next() {
    let folder = Folder::new();
    let (system, mut watch, mut core, thread) = System::with_core(&folder).await;
    let (first, second) = (on(thread, "a:1", json!({})), on(thread, "a:2", json!({})));
    watch.lists(&[("a:1", json!(thread), false)]).await;
    core.hear::<Changed>(|it| !it.screens.is_empty()).await;
    let (_, mut view) = tokio::join!(core.ask::<Stream>(first.clone()), system.films("a:1"));
    until(&core, first.clone(), Playing::Live).await;
    // The view may say so before the list does, and nobody is told that a program is over while it is listed.
    view.says(json!({ "ended": { "why": "stopped", "detail": "" } })).await;
    assert_eq!(until(&core, first.clone(), Playing::Failed).await.reason, None);
    watch.lists(&[]).await;
    assert!(core.hear::<Changed>(|_| true).await.screens.is_empty());
    assert_eq!(core.ask::<Stream>(first.clone()).await.state, Playing::Ended);

    watch.lists(&[("a:2", json!(thread), false)]).await;
    assert_eq!(core.hear::<Changed>(|_| true).await.screens[0].id.as_str(), "a:2");
    assert_eq!(core.ask::<Stream>(first).await.state, Playing::Ended);
    let (_, mut view) = tokio::join!(core.ask::<Stream>(second.clone()), system.viewed("a:2"));
    view.says(json!({ "error": "no view", "why": "four are open", "next": "close one" })).await;
    let failed = until(&core, second.clone(), Playing::Failed).await;
    assert_eq!(failed.reason.as_deref(), Some("no view: four are open"));

    core.stop().await;
}

#[tokio::test]
async fn a_system_that_is_away_ends_no_program_until_it_stays_away() {
    let folder = Folder::new();
    let (system, mut watch, mut core, thread) = System::with_core(&folder).await;
    let list = async |core: &Core| core.call::<List>(ThreadParams { thread_id: thread }).await.screens;
    watch.lists(&[("a:1", json!(thread), true)]).await;
    core.hear::<Changed>(|it| !it.screens.is_empty()).await;
    let asked = on(thread, "a:1", json!({}));
    let (_, mut view) = tokio::join!(core.ask::<Stream>(asked.clone()), system.films("a:1"));
    until(&core, asked.clone(), Playing::Live).await;
    core.ask::<Take>(asked.clone()).await;
    core.hear::<Changed>(|it| it.screens[0].hand.is_some()).await;

    // It starts again, in the middle of a picture: the program goes on, and nobody has its mouse any more.
    view.says(json!({ "frame": { "seq": 2, "key": true, "pts_us": 9, "bytes": 99 } })).await;
    drop((view, watch));
    core.hear::<Changed>(|it| it.screens[0].hand.is_none()).await;
    let away = until(&core, asked.clone(), Playing::Failed).await;
    assert_eq!(away.reason.as_deref(), Some("BoiteOS does not answer"));
    assert_eq!(list(&core).await.len(), 1);
    // Whoever watches is told once it is back, though the list is the same, and has the picture again at once.
    let mut watch = system.watched().await;
    watch.lists(&[("a:1", json!(thread), false)]).await;
    assert_eq!(core.hear::<Changed>(|_| true).await.screens, list(&core).await);
    let (_, _view) = tokio::join!(core.ask::<Stream>(asked.clone()), system.films("a:1"));
    until(&core, asked.clone(), Playing::Live).await;

    // It takes the next call and says nothing more.
    let left = Instant::now();
    drop(watch);
    let empty = core.hear::<Changed>(|it| it.screens.is_empty()).await;
    assert!(left.elapsed() > Duration::from_secs(14), "{empty:?} after {:?}", left.elapsed());
    assert_eq!(core.ask::<Stream>(asked).await.state, Playing::Ended);
    let mut watch = system.watched().await;
    watch.lists(&[("a:3", json!(thread), false)]).await;
    assert_eq!(core.hear::<Changed>(|_| true).await.screens[0].id.as_str(), "a:3");
    core.stop().await;
}

/// A whole picture of 72 by 160 that `ffmpeg` can read: that of the core in memory.
fn real() -> Vec<u8> {
    let film = include_str!("../../../../packages/ui/src/lib/fake-client/device-stream.ts");
    BASE64.decode(film.split('\'').find(|text| text.starts_with("AAAAAWdC")).unwrap()).unwrap()
}

#[tokio::test]
async fn a_client_that_plays_no_film_has_pictures() {
    let folder = Folder::new();
    let (system, mut watch, mut core, thread) = System::with_core(&folder).await;
    let has_ffmpeg = host::locate("ffmpeg").is_some();
    watch.lists(&[("a:1", json!(thread), false), ("a:2", json!(thread), false)]).await;
    core.hear::<Changed>(|it| !it.screens.is_empty()).await;
    let pictures = on(thread, "a:1", json!({ "pictures": true }));
    let (_, _view) = tokio::join!(core.ask::<Stream>(pictures.clone()), async {
        let mut view = system.viewed("a:1").await;
        view.begins("h264").await;
        view.shows(true, &real()).await;
        view
    });
    if has_ffmpeg {
        let live = until(&core, pictures, Playing::Live).await;
        let picture = live.picture.unwrap();
        assert_eq!((&*picture.codec, picture.size.width, picture.screen.width), ("jpeg", 320, 640));
        let jpeg = BASE64.decode(&live.chunks[0].base64).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]), "{} bytes", jpeg.len());
        // The one who plays films has the film still.
        let film = core.ask::<Stream>(on(thread, "a:1", json!({}))).await.picture.unwrap();
        assert!(film.codec.starts_with("avc1."), "{}", film.codec);
    } else {
        let why = until(&core, pictures, Playing::Failed).await.reason.unwrap();
        assert!(why.ends_with("the machine of the conversation has no ffmpeg"), "{why}");
    }

    // A system that makes pictures already needs nothing else.
    let asked = on(thread, "a:2", json!({ "pictures": true }));
    let (_, _view) = tokio::join!(core.ask::<Stream>(asked.clone()), async {
        let mut view = system.viewed("a:2").await;
        view.begins("jpeg").await;
        view.shows(true, b"a picture").await;
        view
    });
    let live = until(&core, asked, Playing::Live).await;
    assert_eq!(live.picture.unwrap().codec, "jpeg");
    assert_eq!(BASE64.decode(&live.chunks[0].base64).unwrap(), b"a picture");
    core.stop().await;
}
