//! Files that go with a prompt: how they come, who has them, and when they leave.

mod answers;
mod copies;
mod refused;

use crate::{
    core::{Core, Folder, PIXEL, memory, soon},
    providers::describe,
    threads::purged,
};
use api::{
    ById, MessageId, ThreadId,
    attachments::{
        Append, AppendParams, Appended, Begin, BeginParams, Cancel, Hears, HearsParams, Images, Read, Release,
        ReleaseParams, Upload, UploadParams,
    },
    branches::{self, ForkParams, PointParams},
    messages::{Attachment, Image, Kind, Part, PartParams, Role},
    threads::{self, ThreadParams},
    turns,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use client::Client;
use image::{DynamicImage, ImageFormat};
use serde_json::{Value, json};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};

const MB: usize = 1 << 20;

fn image(data: &str) -> Attachment {
    Attachment { kind: Kind::Image, mime_type: "image/png".into(), data: data.into(), name: Some("dot.png".into()) }
}

fn text(name: &str, text: &str) -> Attachment {
    let data = BASE64_STANDARD.encode(text);
    Attachment { kind: Kind::File, mime_type: "text/plain".into(), data, name: Some(name.into()) }
}

/// What is in a folder, which may not be there.
fn inside(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()).collect()
}

/// Nobody is told when the core clears a folder.
pub async fn emptied(folder: &Path) {
    soon("the core clears it", async || inside(folder).is_empty()).await;
}

/// The path an agent was given, from what it repeats.
fn given(words: &str) -> PathBuf {
    let line = words.lines().find(|line| line.starts_with('{')).unwrap_or_else(|| panic!("no file in {words}"));
    serde_json::from_str::<Value>(line).unwrap()["path"].as_str().unwrap().into()
}

impl Core {
    async fn attach(&mut self, thread: ThreadId, attachments: Vec<Attachment>, ids: Vec<Option<&str>>) {
        let asked = json!({ "threadId": thread, "prompt": "Look.", "attachments": attachments, "attachmentIds": ids });
        let turn = self.ask::<turns::Start>(asked).await;
        self.finished(turn.id).await;
    }

    async fn fork(&self, thread_id: ThreadId, message_id: MessageId) -> ThreadId {
        let asked = ForkParams { point: PointParams { thread_id, message_id }, worktree: false };
        let fork = self.call::<branches::Fork>(asked).await.read().unwrap().id;
        self.subscribe(fork).await;
        fork
    }

    /// Why something is refused.
    async fn refusal<M: api::Method>(&self, params: M::Params) -> String {
        match self.client.call::<M>(&params).await {
            Ok(_) => panic!("{} was accepted", M::NAME),
            Err(problem) => problem.message,
        }
    }
}

async fn append(client: &Client, id: &str, offset: usize, piece: &[u8]) -> Result<Appended, String> {
    let asked = AppendParams { id: id.into(), offset: offset as u64, data: BASE64_STANDARD.encode(piece) };
    client.call::<Append>(&asked).await.map_err(|problem| problem.message)
}

fn begin(bytes: usize) -> BeginParams {
    BeginParams { thread_id: None, name: "../a film.bin".into(), mime_type: "video/mp4".into(), bytes: bytes as u64 }
}

#[tokio::test]
async fn a_large_file_goes_to_the_disk_and_not_to_memory() {
    const PIECES: usize = 40;
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let (files, incoming) = (folder.data().join("files"), folder.data().join("incoming"));
    let before = memory(core.pid());
    let mut most = before;

    let piece = |index: usize| vec![index as u8; MB];
    let id = core.call::<Begin>(begin(PIECES * MB)).await.id;
    for index in 0..PIECES - 1 {
        let answer = append(&core.client, &id, index * MB, &piece(index)).await.unwrap();
        assert_eq!((answer.offset, answer.file.is_none()), (((index + 1) * MB) as u64, true));
        if index % 6 == 0 {
            most = most.max(memory(core.pid()));
        }
    }
    assert!(inside(&files).is_empty(), "nobody sees a file that is not whole");
    assert_eq!(
        append(&core.client, &id, 0, b"a").await.unwrap_err(),
        format!("offset: expected {} and no pending write", (PIECES - 1) * MB)
    );
    let last = AppendParams { id, offset: ((PIECES - 1) * MB) as u64, data: BASE64_STANDARD.encode(piece(PIECES - 1)) };
    let named = format!("upload:{}:{}", last.id, PIECES * MB);
    let film = core.call::<Append>(last).await.file.expect("it is whole");
    assert_eq!(film.data, named, "a client knows the name of it from the start");
    let more = most.max(memory(core.pid())) - before;
    // 15 for this one, 18 for one of 240, and 21 on a busy Mac: what a few pieces weigh on their way, whatever the size.
    assert!(more < 30 * MB, "it took {} MB", more / MB);

    core.attach(thread, vec![film.clone()], vec![]).await;
    let path = given(&core.last_words(thread).await);
    assert!(path.starts_with(&files) && path.ends_with("file-.._a film.bin"), "{path:?}");
    let written = fs::read(&path).unwrap();
    assert!(written.len() == PIECES * MB && written.chunks(MB).enumerate().all(|(index, read)| read == piece(index)));
    let head = core.messages(thread).await[0].head.id;
    let part = PartParams { thread_id: thread, message_id: head, part_index: 1 };
    assert!(core.refusal::<Read>(part.into()).await.ends_with(&*path.to_string_lossy()), "it says where it is");

    // A client that leaves takes what it was sending with it.
    let (other, events) = core.another().await;
    let id = other.call::<Begin>(&begin(3)).await.unwrap().id;
    append(&other, &id, 0, b"ab").await.unwrap();
    assert_eq!(
        append(&core.client, &id, 2, b"c").await.unwrap_err(),
        "id: expected an active upload on this connection"
    );
    let foreign = core.refusal::<Cancel>(ById { id }).await;
    assert_eq!(foreign, "id: expected an active upload on this connection");
    assert_eq!(inside(&incoming).len(), 1);
    // One that is whole leaves the disk when its client takes it back, unless something names it.
    let whole = core.call::<Begin>(begin(1)).await.id;
    append(&core.client, &whole, 0, b"a").await.unwrap();
    assert!(files.join(&whole).exists());
    let denied = other.call::<Cancel>(&ById { id: whole.clone() }).await.unwrap_err();
    assert_eq!((denied.code, denied.message), (api::code::REFUSED, foreign), "it is not the parameter that is wrong");
    let named = film.data.split(':').nth(1).unwrap().to_owned();
    for id in [&whole, &named] {
        core.call::<Cancel>(ById { id: id.clone() }).await;
    }
    soon("it left the disk", async || !files.join(&whole).exists()).await;
    assert!(files.join(&named).exists(), "a message has this one");
    let gone = append(&core.client, &whole, 1, b"a").await.unwrap_err();
    assert_eq!(gone, "id: expected an active upload on this connection");
    drop((other, events));
    emptied(&incoming).await;
    core.stop().await;
}

#[tokio::test]
async fn an_image_is_kept_once_and_shown_before_it_is_there() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let sent = core.call::<Upload>(UploadParams { attachment: image(PIXEL) }).await.id;
    core.attach(thread, vec![image("")], vec![Some(&sent)]).await;
    core.attach(thread, vec![image(PIXEL), text("a.txt", "")], vec![]).await;
    assert_eq!(inside(&folder.data().join("files")).len(), 2, "the image, and a file without a byte");

    let said = core.said_by(Role::User, thread).await;
    for message in core.messages(thread).await.iter().filter(|message| said.contains(&message.head.id)) {
        let Part::Image(Image { data, outline, .. }) = message.parts[1].read().unwrap() else { panic!("an image") };
        assert_eq!((data.as_str(), outline.data_deferred, outline.bytes), ("", Some(true), Some(70)));
        assert_eq!((outline.width, outline.height), (Some(1), Some(1)));
        assert!(outline.preview.unwrap().starts_with("data:image/png;base64,"));
        let part = PartParams { thread_id: thread, message_id: message.head.id, part_index: 1 };
        assert_eq!(core.call::<Read>(part.into()).await.data, PIXEL);
    }
    let journal = folder.journal();
    let copies = "SELECT count(*) FROM parts WHERE instr(head, ?1) + instr(body, ?1)";
    assert_eq!(journal.query_row(copies, [&PIXEL[60..]], |row| row.get::<_, i64>(0)).unwrap(), 0);
    // To edit a prompt is to have its files again.
    let rewound = core.rewind(thread, said[1]).await;
    let back = rewound.attachments.iter().map(|file| file.data.as_str()).collect::<Vec<_>>();
    assert_eq!(back, [PIXEL, ""]);
    core.stop().await;
}

/// The same bytes have one name: another prompt may be about to say it.
#[tokio::test]
async fn a_file_given_back_leaves_soon_unless_a_prompt_has_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let upload = async |name: &str| core.call::<Upload>(UploadParams { attachment: text(name, name) }).await.id;
    let (waits, back, said) = (upload("waits.txt").await, upload("back.txt").await, upload("said.txt").await);
    core.attach(thread, vec![text("said.txt", "")], vec![Some(&said)]).await;
    core.call::<Release>(ReleaseParams { ids: vec![back.clone(), said.clone(), "unknown".into()] }).await;
    let minutes = |id: &str| {
        let left = "SELECT until / 60000 - CAST(strftime('%s') AS INTEGER) / 60 FROM files WHERE id = ?1";
        folder.journal().query_row(left, [id], |row| row.get::<_, Option<i64>>(0)).unwrap()
    };
    assert!(minutes(&waits).unwrap() > 23 * 60);
    assert!(minutes(&back).unwrap() <= 11, "{:?} minutes", minutes(&back));
    assert_eq!(minutes(&said), None, "a message has it");
    let due = "SELECT at <= (SELECT until FROM files WHERE id = ?1) FROM timers WHERE what = '\"Files\"'";
    assert!(folder.journal().query_row(due, [&back], |row| row.get::<_, bool>(0)).unwrap());

    core.stop().await;
    folder.journal().execute("UPDATE files SET until = 1 WHERE id = ?1", [&back]).unwrap();
    folder.journal().execute("UPDATE timers SET at = 1 WHERE what = '\"Files\"'", []).unwrap();
    let core = Core::start(&folder).await;
    let files = folder.data().join("files");
    soon("it left the disk", async || !files.join(&back).exists()).await;
    assert!(files.join(&waits).exists() && files.join(&said).exists());
    core.stop().await;
}

#[tokio::test]
async fn a_file_somebody_changed_comes_again_as_it_was() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    for changed in ["the PLAN", "another plan"] {
        core.attach(thread, vec![text("plan.txt", "the plan")], vec![]).await;
        let path = given(&core.last_words(thread).await);
        // An editor writes another file, then gives it the name.
        fs::rename(&path, folder.path().join(changed)).unwrap();
        fs::write(&path, changed).unwrap();
        core.attach(thread, vec![text("plan.txt", "the plan")], vec![]).await;
        assert_eq!(fs::read_to_string(given(&core.last_words(thread).await)).unwrap(), "the plan");
        let kept = inside(path.parent().unwrap());
        assert!(kept.iter().any(|file| fs::read_to_string(file).unwrap() == changed), "{changed} is lost");
    }
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_was_not_there_sees_the_pictures_of_before() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let mut wide = Cursor::new(vec![]);
    DynamicImage::new_rgb8(2560, 90).write_to(&mut wide, ImageFormat::Png).unwrap();
    core.attach(thread, vec![image(&BASE64_STANDARD.encode(wide.into_inner()))], vec![]).await;
    core.attach(thread, vec![image(PIXEL)], vec![]).await;
    let fork = core.fork(thread, core.said_by(Role::User, thread).await[1]).await;
    core.attach(fork, vec![image(PIXEL)], vec![]).await;

    let told = core.last_words(fork).await;
    assert!(told.contains("\n\n1 of the 2 images named above are in this message"), "one is in the prompt: {told}");
    let copies = inside(&folder.data().join("files")).into_iter().map(|kept| kept.join("1280.png"));
    let copy = copies.into_iter().find(|copy| copy.is_file()).expect("a smaller one, for it can be one of many");
    let sizes = [fs::metadata(copy).unwrap().len(), 70].map(|bytes| format!("[image image/png, {bytes} bytes"));
    let seen: Vec<_> = told.split("] ").filter(|seen| seen.starts_with("[image ")).collect();
    assert!(
        seen.len() == 2 && seen.iter().zip(&sizes).all(|(seen, size)| seen.starts_with(size)),
        "{seen:?} {sizes:?}"
    );
    core.stop().await;
}

#[tokio::test]
async fn a_file_stays_for_as_long_as_a_message_has_it() {
    let folder = Folder::new();
    let files = folder.data().join("files");
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.attach(thread, vec![text("notes.txt", "the plan")], vec![]).await;
    let path = given(&core.last_words(thread).await);
    assert_eq!(fs::read_to_string(&path).unwrap(), "the plan");
    let fork = core.fork(thread, core.said_by(Role::User, thread).await[0]).await;

    let forget = "UPDATE trash SET at = 0; UPDATE timers SET at = 0";
    core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    core.stop().await;
    folder.journal().execute_batch(forget).unwrap();
    // What a crash can leave: a file no journal knows, and half of one.
    fs::create_dir_all(files.join("unknown")).unwrap();
    fs::write(files.join("unknown/file-a"), "a").unwrap();
    fs::write(folder.data().join("incoming/half"), "a").unwrap();

    let mut core = Core::start(&folder).await;
    assert!(inside(&folder.data().join("incoming")).is_empty());
    purged(&folder).await;
    core.subscribe(fork).await;
    core.attach(fork, vec![], vec![]).await;
    let told = core.last_words(fork).await;
    assert!(told.contains(&format!("[File: notes.txt, at {}]", path.display())), "a new agent can open it: {told}");
    assert!(path.exists(), "the fork has it");

    core.call::<threads::Remove>(ThreadParams { thread_id: fork }).await;
    core.stop().await;
    folder.journal().execute_batch(forget).unwrap();
    let core = Core::start(&folder).await;
    emptied(&files).await;
    core.stop().await;
}

#[tokio::test]
async fn a_file_that_cannot_go_is_refused_in_words() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let upload = async |attachment| core.refusal::<Upload>(UploadParams { attachment }).await;
    let sentence = "dot.png: the attachment data is not base64 (no data: prefix, no line breaks)";
    assert_eq!(upload(image("data:image/png;base64,AAAA")).await, sentence);
    let named = Attachment { data: "upload:x:1".into(), ..text("a.txt", "") };
    assert_eq!(upload(named.clone()).await, "a.txt: expected the bytes of the file in base64");
    let start = json!({ "threadId": thread.id, "prompt": "Look.", "attachments": [named] });
    let refused = core.refusal::<turns::Start>(serde_json::from_value(start).unwrap()).await;
    assert_eq!(refused, "This file is no longer on this machine. Attach it again.");
    assert!(core.messages(thread.id).await.is_empty(), "nothing was said");

    let asked = |more: (&str, Value)| {
        let mut asked = json!({ "projectId": thread.project_id, "providerId": "echo", "accountId": thread.account_id,
            "model": null });
        asked[more.0] = more.1;
        asked
    };
    assert!(core.ask::<Images>(asked(("threadId", json!(thread.id)))).await.supported);
    assert!(core.ask::<Images>(asked(("worktree", json!(true)))).await.supported);
    let refused = core.refused::<Images>(asked(("incognito", json!(true)))).await;
    assert!(refused.message.starts_with("drafts.images.incognito: "), "{refused:?}");
    let elsewhere = core.incognito("echo").await;
    let refused = core.refused::<Images>(asked(("threadId", json!(elsewhere.id)))).await;
    assert!(refused.message.starts_with("drafts.images.threadId: "), "{refused:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_model_that_listens_says_to_which_sounds() {
    let folder = Folder::new();
    let more = json!({ "protocol": "codex-appserver" });
    describe(&folder, "listens", json!([{ "kind": "path", "value": "sh" }]), more);
    let core = Core::start(&folder).await;
    let account_id = core.thread_with(&folder, "listens").await.account_id;
    // As Codex lists them.
    let models = json!([{ "id": "ear", "name": "Ear", "media": ["audio"] }, { "id": "deaf", "name": "Deaf" }]);
    let kept = json!({ "catalog": { "models": models, "probedAt": 1 } }).to_string();
    let put = "INSERT INTO documents (id, data) VALUES ('models/' || ?1, ?2)";
    folder.journal().execute(put, [account_id.to_string(), kept]).unwrap();
    let sounds = async |model: Option<&str>| {
        let asked = HearsParams { provider_id: "listens".into(), account_id, model: model.map(Into::into) };
        core.call::<Hears>(asked).await.audio
    };
    assert_eq!(sounds(Some("ear")).await, ["wav", "mp3", "m4a", "webm", "ogg"]);
    assert!(sounds(Some("deaf")).await.is_empty() && sounds(None).await.is_empty());
    let other = json!({ "providerId": "echo", "accountId": account_id, "model": "ear" });
    let refused = core.refused::<Hears>(other).await;
    assert_eq!(refused.message, "drafts.media.accountId: expected an account of this provider");
    core.stop().await;
}
