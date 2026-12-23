//! What an agent shows: files and proofs in its conversation, pages of the panel beside it.

use crate::{
    core::{Core, Folder, commands, soon, words},
    group::join,
    workspace::{fetch, head},
};
use api::{
    ThreadId, artifacts,
    attachments::{self, LARGEST},
    messages::{Artifact, File, Message, Part, PartParams, Started},
    panel::{self, Requested, Revealed, Surface},
};
use image::DynamicImage;
use serde_json::{Value, json};
use std::{
    fs,
    net::{TcpListener, TcpStream},
};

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
    core.turn(thread, &lines.join("\n")).await;
    let named = |started: &Started| matches!(started.0.parts[0].read(), Ok(Part::Artifact(found)) if found.answer_paths == ["shots/menu 1.png"]);
    core.hear::<Started>(named).await;
    // It reads the same calls as a proof does.
    core.call::<api::files::ListChanged>(params(json!({ "threadId": thread }))).await;
    // On Windows the folder itself stays for as long as the agent works in it.
    fs::remove_dir_all(project.join("shots")).unwrap();
    fs::remove_file(project.join("film.mp4")).unwrap();

    let messages = core.messages(thread).await;
    let said: String = messages.iter().skip(1).map(|message| words(&message.parts)).collect();
    for expected in [
        "attached: film.mp4\n",
        "place: ![](film.mp4) alone on a line",
        "error: artifacts.publish path leaves the thread's working directory: ",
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
    let mut held = read.clone();
    held["renew"] = film.url.trim_start_matches("/file/").into();
    assert_eq!(core.call::<artifacts::Read>(params(held)).await.url, film.url, "a player goes on");
    assert_ne!(core.call::<artifacts::Read>(params(read)).await.url, film.url);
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
    let lines = ["show notes.txt:2", "open tasks", "show gone.txt", "browse ftp://x"];
    core.prompt(thread, &commands(lines)).await;
    for wanted in [Surface::File { path: "notes.txt".into(), line: Some(2) }, Surface::Tasks] {
        let asked = core.hear::<Requested>(|_| true).await;
        assert_eq!((asked.thread_id, asked.surface), (thread, wanted));
    }
    core.hear::<api::turns::Finished>(|_| true).await;
    let said = core.last_words(thread).await;
    assert_eq!((said.matches("shown: yes").count(), said.matches("error: ").count()), (2, 2), "{said}");

    let shown = core.call::<panel::Reveal>(params(json!({ "target": { "kind": "thread", "threadId": thread } }))).await;
    assert_eq!(shown.delivered, 1);
    core.hear::<Revealed>(|_| true).await;
    // Only what this core knows, on a machine it knows.
    let stranger = "a".repeat(64);
    for (target, field) in [
        (json!({ "kind": "thread", "threadId": ThreadId::new() }), "target.threadId"),
        (json!({ "kind": "thread", "threadId": thread, "coreId": stranger }), "target.coreId"),
        (json!({ "kind": "agent", "agentId": "agent-1", "coreId": stranger }), "target.coreId"),
        (json!({ "kind": "agent", "agentId": "agent-1", "coreId": "laptop" }), "target.coreId"),
    ] {
        let problem = core.refused::<panel::Reveal>(json!({ "target": target })).await;
        assert_eq!(problem.data.unwrap()["field"], field, "{}", problem.message);
    }
    core.stop().await;
}

#[tokio::test]
async fn what_another_machine_has_is_shown_with_the_name_of_that_machine() {
    let folders = [Folder::new(), Folder::new()];
    let (mut near, mut far) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (own, machine) = join(&mut near, &mut far).await;
    let (away, agent) = (ThreadId::new(), json!({ "kind": "agent", "agentId": "agent-1", "coreId": machine }));
    for (target, shown) in [
        (json!({ "kind": "thread", "threadId": away, "coreId": machine }), None),
        (agent, None),
        // What is here is shown as it was before there were other machines.
        (
            json!({ "kind": "agent", "agentId": "agent-1", "coreId": own }),
            Some(json!({ "kind": "agent", "agentId": "agent-1" })),
        ),
    ] {
        assert_eq!(near.ask::<panel::Reveal>(json!({ "target": target })).await.delivered, 1);
        let Revealed { target: told } = near.hear(|_: &Revealed| true).await;
        assert_eq!(json!(told), shown.unwrap_or(target));
    }
    near.stop().await;
    far.stop().await;
}

/// It says the same with a browser on this machine and without one, but for what only a browser knows.
#[tokio::test]
async fn an_agent_draws_a_page_in_its_answer() {
    let folder = Folder::new();
    let project = folder.path().join("project");
    fs::write(project.join("app.css"), "p { color: var(--foreground) }").unwrap();
    let page = |body: &str| format!("<title>How it works</title><link rel=\"stylesheet\" href=\"app.css\">{body}");
    fs::write(project.join("flow.html"), page("<p>First, then</p>")).unwrap();
    fs::write(project.join("far.html"), page("<script src=\"https://example.com/x.js\"></script>")).unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let lines = ["view flow.html", "view far.html", "view app.css", "view help", "view check flow.html --scheme light"];
    core.turn(thread, &commands(lines)).await;
    let said: String = core.messages(thread).await.iter().skip(1).map(|message| words(&message.parts)).collect();
    for expected in [
        "view: How it works\nchecked: ",
        "place: ![How it works](flow.html) alone on a line",
        "artifacts.view page is not ready to show. Fix the file and run the command again:\n- ",
        "artifacts.view path must be an HTML file",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    let [(message, Part::Artifact(shown))] = &published(&core, thread).await[..] else { panic!("one page:\n{said}") };
    let view = shown.view.as_ref().unwrap();
    assert_eq!((&*view.title, view.source.as_deref()), ("How it works", Some("flow.html")));
    let read = json!({ "threadId": thread, "messageId": message.head.id, "artifactId": shown.id, "view": true });
    let shown = core.call::<artifacts::Read>(params(read)).await;
    let (status, whole) = fetch(&core.url, &shown.url, "");
    assert!(shown.url.starts_with("/view/") && status == "200", "{} {status}", shown.url);
    assert!(whole.contains("var(--foreground)") && !whole.contains("app.css"), "its style came with it");
    let policy = head(&core.url, &shown.url, "content-security-policy");
    assert!(policy.starts_with("sandbox allow-scripts; default-src 'none'; "), "{policy}");

    let block = core.call::<artifacts::Block>(params(json!({ "html": "<p>Drawn here</p>" }))).await;
    let again = core.call::<artifacts::Block>(params(json!({ "html": "<p>Drawn here</p>" }))).await;
    assert_eq!(block.url, again.url);
    assert!(fetch(&core.url, &block.url, "").1.contains("<p>Drawn here</p>"));
    assert_eq!(fetch(&core.url, "/view/none", "").0, "404");
    core.stop().await;
}

/// What it tries is seen by the browser that checks a page, where there is one.
#[tokio::test]
async fn a_page_that_tries_to_leave_stays() {
    let folder = Folder::new();
    let project = folder.path().join("project");
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = elsewhere.local_addr().unwrap();
    let tries = "
        const url = 'http://ADDRESS/', refused = [], tell = name => () => refused.push(name);
        const attempt = (name, act) => { try { if (!act()) refused.push(name); } catch { refused.push(name); } };
        fetch(url).catch(tell('fetch'));
        Object.assign(new Image(), { onerror: tell('image'), src: url });
        attempt('socket', () => { new WebSocket('ws://ADDRESS/').onerror = tell('socket'); return true; });
        attempt('beacon', () => { navigator.sendBeacon(url); return true; });
        document.head.append(Object.assign(document.createElement('link'), { rel: 'preconnect', href: url }));
        attempt('window', () => window.open(url));
        attempt('storage', () => localStorage);
        attempt('cookie', () => { document.cookie = 'a=1'; return document.cookie; });
        attempt('app', () => parent.document);
        attempt('top', () => { top.location = url; return true; });
        document.forms[0].submit();
        window.found = () => refused.filter((name, at) => refused.indexOf(name) === at).sort();";
    let page = format!("<form action=\"http://{address}/\"></form><script>{tries}</script>");
    fs::write(project.join("leave.html"), page.replace("ADDRESS", &address.to_string())).unwrap();
    fs::write(project.join("found.js"), "return found()").unwrap();
    fs::write(project.join("go.html"), format!("<p>Hi</p><script>location = 'http://{address}/?secret'</script>"))
        .unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let lines = ["/run boite view check leave.html --script found.js", "/run boite view go.html"];
    core.turn(thread, &lines.join("\n")).await;
    let said: String = core.messages(thread).await.iter().skip(1).map(|message| words(&message.parts)).collect();
    core.stop().await;
    if said.contains("no available browser") {
        return eprintln!("skipped: no browser on this machine");
    }
    let refused = r#"result: 330px ["app","cookie","fetch","image","socket","storage","top","window"]"#;
    for expected in [refused, "refused by connect-src", "refused by img-src", "it went to another address"] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    // A form that left would have taken the page along, and there would be no result. The browser that checks finds no
    // address, or it would knock at this one before it reads the policy.
    elsewhere.set_nonblocking(true).unwrap();
    assert!(elsewhere.accept().is_err(), "somebody came:\n{said}");
}

#[tokio::test]
async fn a_preview_serves_a_page_with_the_files_beside_it() {
    let folder = Folder::new();
    let project = folder.path().join("project");
    fs::create_dir(project.join("site")).unwrap();
    for (name, text) in [("index.html", "<p>Hi</p>"), ("app.js", "1"), (".env", "KEY=1"), ("notes.txt", "mine")] {
        fs::write(project.join("site").join(name), text).unwrap();
    }
    fs::write(project.join("outside.js"), "2").unwrap();
    let decided = folder.path().join("policy.json").to_string_lossy().into_owned();
    let core = Core::start_with(&folder, [("BOITE_POLICY_FILE", decided)]).await;
    let thread = core.thread(&folder).await.id;
    let asked = json!({ "threadId": thread, "path": "site/index.html" });
    let opened = core.call::<artifacts::Preview>(params(asked.clone())).await;
    let same = core.call::<artifacts::Preview>(params(asked.clone())).await;
    assert_eq!((&same.url, same.shown), (&opened.url, true), "one address for as long as it is open");

    let (origin, path) = opened.url.split_at(opened.url[7..].find('/').unwrap() + 7);
    let beside = |name: &str| path.replace("index.html", name);
    assert_eq!(fetch(origin, path, ""), ("200".into(), "<p>Hi</p>".into()));
    assert_eq!(fetch(origin, &beside("app.js"), "Range: bytes=0-0\r\n"), ("206".into(), "1".into()));
    for hidden in [".env", "notes.txt", "../outside.js", "%2e%2e/outside.js", "..%2foutside.js", ""] {
        assert_eq!(fetch(origin, &beside(hidden), "").0, "404", "{hidden}");
    }
    assert_eq!(fetch(origin, "/other/index.html", "").0, "404");
    let policy = || head(origin, path, "content-security-policy");
    assert!(policy().starts_with("sandbox allow-scripts allow-same-origin; ") && !policy().contains("connect-src"));
    fs::write(folder.path().join("policy.json"), r#"{ "previews": { "remoteResources": false } }"#).unwrap();
    assert!(policy().contains("; default-src 'self' data: blob:; "), "{}", policy());

    let put_away = json!({ "threadId": thread });
    core.call::<api::threads::Archive>(params(put_away)).await;
    let port = origin.rsplit(':').next().unwrap();
    let door = format!("127.0.0.1:{port}");
    soon("nobody listens once it is put away", async || TcpStream::connect(&door).is_err()).await;
    core.stop().await;
}
