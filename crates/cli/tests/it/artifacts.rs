//! What an agent shows: files and proofs in its conversation, pages of the panel beside it.

use crate::{
    core::{Core, Folder, words},
    workspace::fetch,
};
use api::{
    ThreadId, artifacts,
    attachments::{self, LARGEST},
    messages::{Artifact, File, Message, Part, PartParams, Started},
    panel::{self, Requested, Revealed, Surface},
};
use image::DynamicImage;
use serde_json::{Value, json};
use std::fs;

/// The messages with something published, and what that is.
async fn published(core: &Core, thread: ThreadId) -> Vec<(Message, Part)> {
    let messages = core.messages(thread).await.into_iter();
    let parts = messages.filter_map(|message| Some((message.parts.last()?.read().unwrap(), message)));
    parts.filter(|(part, _)| matches!(part, Part::File(_) | Part::Artifact(_))).map(|(part, of)| (of, part)).collect()
}

fn params<T: serde::de::DeserializeOwned>(params: Value) -> T {
    serde_json::from_value(params).unwrap()
}

#[tokio::test]
async fn what_an_agent_publishes_stays_as_it_was() {
    let folder = Folder::new();
    let project = folder.path().join("project");
    fs::create_dir(project.join("shots")).unwrap();
    for (name, wide) in [("home.png", 2000), ("menu 1.png", 40)] {
        DynamicImage::new_rgb8(wide, 20).save(project.join("shots").join(name)).unwrap();
    }
    fs::write(project.join("film.mp4"), vec![7; LARGEST as usize + 1]).unwrap();
    fs::write(folder.path().join("secret.txt"), "not of the project").unwrap();

    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let lines = [
        "/tool passed",
        "/run boite attach film.mp4",
        "/run boite attach shots/home.png",
        "/run boite attach ../secret.txt",
        "/run boite proof passed the-rest shots/home.png",
        "/run boite proof failed the-rest",
        "Here is the menu:",
        "![](shots/menu%201.png)",
        "![](film.mp4)",
        "![](shots/home.png)",
    ];
    let turn = core.prompt(thread, &lines.join("\n")).await;
    core.finished(turn.id).await;
    let named = |started: &Started| matches!(started.0.parts[0].read(), Ok(Part::Artifact(found)) if found.answer_paths == ["shots/menu 1.png"]);
    core.hear::<Started>(named).await;
    // It reads the same calls as a proof does.
    core.call::<api::files::ListChanged>(params(json!({ "threadId": thread }))).await;
    fs::remove_dir_all(&project).unwrap();
    fs::create_dir(&project).unwrap();

    let messages = core.messages(thread).await;
    let said: String = messages.iter().skip(1).map(|message| words(&message.parts)).collect();
    for expected in [
        "attached: film.mp4\n",
        "place: ![](film.mp4) alone on a line",
        "secret.txt is outside the folder of this conversation.",
        "no tool output of this thread has the line \"failed\"",
        "```\necho passed\npassed\n```\n\nthe-rest",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    let [
        (film, Part::Artifact(Artifact { id, .. })),
        (home, Part::File(File { data, outline, .. })),
        _,
        (_, Part::Artifact(menu)),
    ] = &published(&core, thread).await[..]
    else {
        panic!("a film, a picture twice, and the one the answer names")
    };
    assert_eq!((data.as_str(), outline.width, menu.outline.width), ("", Some(2000), Some(40)));
    let read = json!({ "threadId": thread, "messageId": film.head.id, "artifactId": id });
    let film = core.call::<artifacts::Read>(params(read.clone())).await;
    assert_eq!((film.bytes, &*film.mime_type, &*film.name), (LARGEST + 1, "video/mp4", "film.mp4"));
    assert_eq!(core.call::<artifacts::Read>(params(read)).await.url, film.url, "a player goes on");
    let (status, bytes) = fetch(&core.url, &film.url, "");
    assert_eq!((&*status, bytes.len() as u64), ("200", LARGEST + 1));

    let part = PartParams { thread_id: thread, message_id: home.head.id, part_index: 0 };
    let mut small = json!(part);
    (small["previewMax"], small["ticket"]) = (320.into(), true.into());
    let small = core.call::<attachments::Read>(params(small)).await;
    assert_eq!((small.mime_type.as_deref(), &*small.data), (Some("image/jpeg"), ""));
    assert!(small.url.is_some_and(|url| url.starts_with("/file/")) && small.bytes < outline.bytes);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_opens_the_panel_of_its_conversation() {
    let folder = Folder::new();
    fs::write(folder.path().join("project/notes.txt"), "one\ntwo\n").unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let lines = ["show notes.txt:2", "browse http://localhost:3000/", "open tasks", "show gone.txt", "browse ftp://x"];
    core.prompt(thread, &lines.map(|line| format!("/run boite {line}")).join("\n")).await;
    for wanted in [
        Surface::File { path: "notes.txt".into(), line: Some(2) },
        Surface::Browser { url: "http://localhost:3000/".into(), artifact: None },
        Surface::Tasks,
    ] {
        let asked = core.hear::<Requested>(|_| true).await;
        assert_eq!((asked.thread_id, asked.surface), (thread, wanted));
    }
    core.hear::<api::turns::Finished>(|_| true).await;
    let said = core.last_words(thread).await;
    assert_eq!((said.matches("shown: yes").count(), said.matches("error: ").count()), (3, 2), "{said}");

    let shown = core.call::<panel::Reveal>(params(json!({ "target": { "kind": "thread", "threadId": thread } }))).await;
    assert_eq!(shown.delivered, 1);
    core.hear::<Revealed>(|_| true).await;
    let unknown = params(json!({ "target": { "kind": "thread", "threadId": ThreadId::new() } }));
    assert!(core.client.call::<panel::Reveal>(&unknown).await.is_err());
    core.stop().await;
}
