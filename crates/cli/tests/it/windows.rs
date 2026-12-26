//! An agent that looks at the windows of a machine, here those of a screen in memory with real programs on it.
#![cfg(target_os = "linux")]

use crate::core::{Core, Folder, soon};
use api::{
    ThreadId,
    messages::{Part, PartChanged, Started},
    projects::ProjectParams,
    threads::{Archive, ArchiveParams, Thread, ThreadParams, ThreadStatus, Updated},
    turns::Stop,
    windows::{
        Allowlist, Answer, Ask, CaptureKind, Changed, Consent, ConsentParams, Frame, FrameParams, Framed, List, Listed,
        Revoke, RevokeParams, Taken, Target, Watch, WatchParams, WindowId,
    },
};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
};

/// The title of a window, which nobody is told before a person allows its program.
const TITLE: &str = "An invoice of 51 euros";

/// A screen nobody sees. It ends with the test, and the programs on it with it.
pub struct Screen {
    name: String,
    children: Vec<Child>,
}

impl Screen {
    /// `None` where these programs are not installed, which the test then says.
    pub fn open(programs: &[&str]) -> Option<Self> {
        let is_there = |program: &&&str| {
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .any(|folder| folder.join(program).is_file())
        };
        if let Some(missing) = ["Xvfb"].iter().chain(programs).find(|program| !is_there(program)) {
            eprintln!("skipped: {missing} is not installed here");
            return None;
        }
        let mut command = Command::new("Xvfb");
        // Without the last, it starts afresh when the one program on it ends, and turns away the next.
        command.args(["-displayfd", "1", "-screen", "0", "800x600x24", "-nolisten", "tcp", "-noreset"]);
        let mut server = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        assert!(!number.trim().is_empty(), "the screen says which it is");
        Some(Self { name: format!(":{}", number.trim()), children: vec![server] })
    }

    /// Opens the window of a program.
    pub fn show(&mut self, program: &str, args: &[&str]) {
        let mut command = Command::new(program);
        command.args(args).env("DISPLAY", &self.name).stdout(Stdio::null()).stderr(Stdio::null());
        self.children.push(command.spawn().unwrap());
    }

    /// Ends the last program that was opened.
    pub fn close(&mut self) {
        let mut last = self.children.pop().unwrap();
        last.kill().unwrap();
        last.wait().unwrap();
    }

    /// For a core that has this screen before it, whatever the one of who runs the tests is.
    pub fn env(&self) -> Vec<(&'static str, String)> {
        vec![("DISPLAY", self.name.clone()), ("WAYLAND_DISPLAY", String::new()), ("XDG_SESSION_TYPE", "x11".into())]
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // The programs first, or they complain that their screen is gone.
        for child in self.children.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A core, a conversation that has begun, and one window on the screen.
async fn begun(folder: &Folder, screen: &mut Screen) -> (Core, Thread, WindowId) {
    screen.show("xmessage", &["-title", TITLE, "-geometry", "300x200", "What is in it"]);
    let mut core = Core::start_with(folder, screen.env()).await;
    let thread = core.thread(folder).await;
    core.turn(thread.id, "hello").await;
    soon("it is shown", async || windows(&core, thread.id).await.windows.len() == 1).await;
    let id = windows(&core, thread.id).await.windows[0].id;
    (core, thread, id)
}

async fn windows(core: &Core, thread_id: ThreadId) -> Listed {
    core.call::<List>(ThreadParams { thread_id }).await
}

/// The next card that asks for a window.
async fn asked(core: &mut Core) -> Ask {
    let ask = |event: &Started| match event.0.parts[0].read() {
        Ok(Part::WindowConsent(ask)) => Some(ask),
        _ => None,
    };
    let event = core.hear::<Started>(|event| ask(event).is_some()).await;
    ask(&event).unwrap()
}

async fn answer(core: &Core, thread_id: ThreadId, ask: &Ask, answer: Answer) {
    core.call::<Consent>(ConsentParams { thread_id, request_id: ask.request_id, answer }).await;
}

/// How the next card that closes did.
async fn closed(core: &mut Core) -> Answer {
    let how = |event: &PartChanged| match event.part.read() {
        Ok(Part::WindowConsent(ask)) => ask.answer,
        _ => None,
    };
    how(&core.hear::<PartChanged>(|event| how(event).is_some()).await).unwrap()
}

fn captures(messages: &[api::messages::Message]) -> Vec<Taken> {
    let parts = messages.iter().flat_map(|message| &message.parts);
    let taken = parts.filter_map(|part| match part.read() {
        Ok(Part::WindowCapture(taken)) => Some(taken),
        _ => None,
    });
    taken.collect()
}

/// What a command of the agent printed.
async fn ran(core: &mut Core, thread: ThreadId, command: &str) -> String {
    core.turn(thread, &format!("/run {command}")).await;
    core.last_words(thread).await
}

fn has_colors(picture: &Path) -> bool {
    let picture = image::open(picture).unwrap().into_rgb8();
    let first = *picture.get_pixel(0, 0);
    picture.pixels().any(|pixel| *pixel != first)
}

#[tokio::test]
async fn a_window_is_shown_to_an_agent_once_a_person_allows_its_program() {
    let Some(mut screen) = Screen::open(&["xmessage"]) else { return };
    let folder = Folder::new();
    let (mut core, thread, id) = begun(&folder, &mut screen).await;
    let project = host::real(folder.path()).unwrap().join("project");

    // Its title is told neither in the list nor by a search.
    let listed = ran(&mut core, thread.id, "boite window list").await;
    assert!(listed.contains(&format!("{id}  xmessage  pid ")) && listed.contains("300x200"), "{listed}");
    let found = ran(&mut core, thread.id, "boite window screenshot --title invoice").await;
    assert!(found.contains("There is no such window") && !found.contains("51 euros"), "{found}");

    let turn = core.prompt(thread.id, "/run boite window screenshot --process XMessage.exe --output seen.png").await;
    let card = asked(&mut core).await;
    assert_eq!((card.kind, card.process.as_str(), card.answer), (CaptureKind::Screenshot, "xmessage", None));
    assert!(!project.join("seen.png").exists(), "nobody has answered yet");
    core.hear::<Updated>(|row| row.0.read().unwrap().status == ThreadStatus::Waiting).await;
    answer(&core, thread.id, &card, Answer::Once).await;
    core.hear::<Updated>(|row| row.0.read().unwrap().status == ThreadStatus::Running).await;
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    let file = project.join("seen.png");
    assert!(said.contains(&format!("path: {}\nsize: 300x200 pixels (window 300x200)", file.display())), "{said}");
    assert!(has_colors(&file), "the window has a text in it");

    // The conversation says so, with a copy that stays whatever becomes of the file.
    fs::remove_file(&file).unwrap();
    let messages = core.messages(thread.id).await;
    let [taken] = &captures(&messages)[..] else { panic!("{messages:?}") };
    assert_eq!((taken.size.width, taken.size.height, taken.kind), (300, 200, CaptureKind::Screenshot));
    assert!(taken.thumbnail.is_some() && taken.artifact_id.is_some(), "{taken:?}");

    // Once is once. From now on, always.
    let turn =
        core.prompt(thread.id, "/run boite window screenshot --process xmessage --crop 0,0,0.5,0.5 --max 50").await;
    let card = asked(&mut core).await;
    answer(&core, thread.id, &card, Answer::Always).await;
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains("size: 50x33 pixels (window 300x200)"), "{said}");
    let [window] = &windows(&core, thread.id).await.windows[..] else { panic!("there is one") };
    assert_eq!((window.title.as_deref(), window.allowed), (Some(TITLE), true));
    let said = ran(&mut core, thread.id, "boite window screenshot --title INVOICE").await;
    assert!(said.contains("path: "), "it asks no more: {said}");

    // Until the owner takes it back.
    let watch = WatchParams { thread_id: thread.id, target: Target::Id(id) };
    assert_eq!(core.call::<Watch>(watch).await.watch.title.as_deref(), Some(TITLE));
    let project_id = thread.project_id.unwrap();
    let apps = core.call::<Allowlist>(ProjectParams { project_id }).await.apps;
    let path = apps[0].path.clone();
    assert!(core.call::<Revoke>(RevokeParams { project_id, path }).await.apps.is_empty());
    assert_eq!(windows(&core, thread.id).await.watch.unwrap().title, None, "the panel tells no more than the list");
    let turn = core.prompt(thread.id, &format!("/run boite window screenshot --id {id}")).await;
    let card = asked(&mut core).await;
    answer(&core, thread.id, &card, Answer::Refuse).await;
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains("The person refused") && !said.contains("path: "), "{said}");

    // Neither the title nor a picture is in the log.
    let log = folder.holding(TITLE);
    assert!(log.iter().all(|file| !file.to_string_lossy().contains("logs")), "{log:?}");
    core.stop().await;
}

#[tokio::test]
async fn an_excluded_program_is_never_asked_for() {
    let Some(mut screen) = Screen::open(&["xmessage"]) else { return };
    let folder = Folder::new();
    let (mut core, thread, id) = begun(&folder, &mut screen).await;
    let turn = core.prompt(thread.id, &format!("/run boite window screenshot --id {id}")).await;
    let card = asked(&mut core).await;
    // Excluded while the card waits: the answer comes too late.
    core.set(json!({ "windowCaptureExclusions": ["XMESSAGE"] })).await;
    answer(&core, thread.id, &card, Answer::Always).await;
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(said.contains("xmessage is never shown") && !said.contains("path: "), "{said}");

    core.heard();
    let said = ran(&mut core, thread.id, "boite window screenshot --process xmessage").await;
    assert!(said.contains("xmessage is never shown"), "{said}");
    let messages = core.messages(thread.id).await;
    let parts = messages.iter().flat_map(|message| &message.parts).map(|part| part.read().unwrap());
    let cards = parts.filter(|part| matches!(part, Part::WindowConsent(_) | Part::WindowCapture(_))).count();
    assert_eq!(cards, 1, "only the first asked, and nothing was captured");
    let [window] = &windows(&core, thread.id).await.windows[..] else { panic!("there is one") };
    assert!(window.excluded == Some(true) && window.title.is_none() && !window.allowed, "{window:?}");
    core.stop().await;
}

const PLACES: &str = r#"exec 2>&1
boite window screenshot --process xmessage --output "$PWD/first.png"
boite window screenshot --process xmessage --output "$PWD/first.png"
boite window screenshot --process xmessage --output "$PWD/../beside.png"
boite window screenshot --process xmessage --output "$PWD/out/beside.png"
boite window screenshot --process xmessage --output "$PWD/first.txt"
boite window clip --process xmessage --seconds 1 --fps 4 --max 600 --output sheet.png
"#;

#[tokio::test]
async fn a_picture_goes_nowhere_but_where_the_conversation_works() {
    let Some(mut screen) = Screen::open(&["xmessage"]) else { return };
    let folder = Folder::new();
    let (mut core, thread, _) = begun(&folder, &mut screen).await;
    let project = folder.path().join("project");
    fs::write(project.join("script"), PLACES).unwrap();
    std::os::unix::fs::symlink(folder.path(), project.join("out")).unwrap();
    let turn = core.prompt(thread.id, "/run sh script").await;
    let card = asked(&mut core).await;
    answer(&core, thread.id, &card, Answer::Always).await;
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert_eq!(said.matches("path: ").count(), 2, "{said}");
    assert!(said.contains("first.png is there already"), "{said}");
    assert_eq!(said.matches("A picture is written in the folder of the conversation").count(), 2, "{said}");
    assert!(said.contains("expected the absolute path of a new .png file"), "{said}");
    assert!(said.contains("frames: 4 over 1 s at 4 fps"), "{said}");
    assert!(!folder.path().join("beside.png").exists());
    let sheet = image::open(project.join("sheet.png")).unwrap();
    assert!(sheet.width() <= 600 && sheet.height() > 300, "{}x{}", sheet.width(), sheet.height());
    core.stop().await;
}

#[tokio::test]
async fn a_card_closes_with_whoever_waits_for_it() {
    let Some(mut screen) = Screen::open(&["xmessage"]) else { return };
    let folder = Folder::new();
    let (mut core, thread, _) = begun(&folder, &mut screen).await;
    let look = "/run boite window screenshot --process xmessage";
    // Its turn stops.
    core.prompt(thread.id, look).await;
    asked(&mut core).await;
    core.ask::<Stop>(json!({ "threadId": thread.id })).await;
    assert_eq!(closed(&mut core).await, Answer::Expired);
    core.rests(thread.id).await;
    // Two that ask the same wait for one answer.
    fs::write(
        folder.path().join("project/script"),
        "boite window screenshot --process xmessage & boite window screenshot --process xmessage & wait",
    )
    .unwrap();
    let turn = core.prompt(thread.id, "/run sh script").await;
    let card = asked(&mut core).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    answer(&core, thread.id, &card, Answer::Once).await;
    core.finished(turn.id).await;
    assert_eq!(core.last_words(thread.id).await.matches("path: ").count(), 2);
    // Who allowed a picture did not allow a clip.
    let both = "boite window screenshot --process xmessage & boite window clip --process xmessage --seconds 1 & wait";
    fs::write(folder.path().join("project/script"), both).unwrap();
    let turn = core.prompt(thread.id, "/run sh script").await;
    let cards = [asked(&mut core).await, asked(&mut core).await];
    for card in &cards {
        let is_picture = card.kind == CaptureKind::Screenshot;
        answer(&core, thread.id, card, if is_picture { Answer::Once } else { Answer::Refuse }).await;
    }
    core.finished(turn.id).await;
    let said = core.last_words(thread.id).await;
    assert!(cards[0].kind != cards[1].kind && said.matches("path: ").count() == 1, "{said}");
    assert!(said.contains("The person refused"), "{said}");
    // The core goes, and the card with it.
    core.prompt(thread.id, look).await;
    let card = asked(&mut core).await;
    core.crash().await;
    let core = Core::start_with(&folder, screen.env()).await;
    let messages = core.messages(thread.id).await;
    let parts = messages.iter().flat_map(|message| &message.parts).map(|part| part.read().unwrap());
    let cards: Vec<_> = parts
        .filter_map(|part| match part {
            Part::WindowConsent(ask) => Some((ask.request_id, ask.answer)),
            _ => None,
        })
        .collect();
    assert_eq!(cards.last(), Some(&(card.request_id, Some(Answer::Expired))));
    core.stop().await;
}

#[tokio::test]
async fn a_panel_shows_a_window_while_somebody_looks() {
    let Some(mut screen) = Screen::open(&["xmessage", "xclock"]) else { return };
    let folder = Folder::new();
    let (mut core, thread, id) = begun(&folder, &mut screen).await;
    let thread_id = thread.id;
    let turn = core.prompt(thread_id, "/run boite window watch --process xmessage").await;
    let card = asked(&mut core).await;
    assert_eq!(card.kind, CaptureKind::Stream);
    answer(&core, thread_id, &card, Answer::Once).await;
    let watch = core.hear::<Changed>(|_| true).await.watch.unwrap();
    assert_eq!((watch.window_id, watch.title), (id, None), "allowed once, so its title stays unknown");
    core.finished(turn.id).await;
    assert!(captures(&core.messages(thread_id).await).is_empty(), "nobody looked yet");

    let frame = |previous: Option<String>| FrameParams {
        thread_id,
        window_id: id,
        max_width: Some(160),
        quality: None,
        previous,
    };
    let first: Framed = core.call::<Frame>(frame(None)).await;
    assert_eq!((first.size.width, first.size.height), (160, 107));
    assert!(first.base64.is_some());
    let again = core.call::<Frame>(frame(Some(first.id.clone()))).await;
    assert!(again.unchanged == Some(true) && again.base64.is_none() && again.id == first.id);
    let [taken] = &captures(&core.messages(thread_id).await)[..] else { panic!("one card for one look") };
    assert_eq!((taken.kind, taken.path.as_deref()), (CaptureKind::Stream, None));

    // It closes with its window, and shows no other.
    screen.close();
    let gone = loop {
        if let Err(problem) = core.client.call::<Frame>(&frame(None)).await {
            break problem;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    };
    assert_eq!(gone.data.unwrap()["code"], "gone");
    assert!(core.hear::<Changed>(|_| true).await.watch.is_none());

    // It is empty again once the conversation is put away.
    screen.show("xclock", &["-geometry", "200x200"]);
    soon("it is shown", async || !windows(&core, thread_id).await.windows.is_empty()).await;
    let target = Target::Process(api::rules::Program("xclock".into()));
    let (client, _events) = core.another().await;
    let watching = host::task::spawn(async move { client.call::<Watch>(&WatchParams { thread_id, target }).await });
    let card = asked(&mut core).await;
    core.call::<Archive>(ArchiveParams { thread_id, archived: Some(true), only_if_idle: false }).await;
    assert_eq!(closed(&mut core).await, Answer::Expired);
    assert!(watching.await.unwrap().unwrap_err().message.contains("Nobody answered"));
    let late = ConsentParams { thread_id, request_id: card.request_id, answer: Answer::Always };
    assert!(core.client.call::<Consent>(&late).await.is_err(), "it is too late to answer");
    core.stop().await;
}
