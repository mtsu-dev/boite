//! What an agent shows: files and proofs in its conversation, pages of the panel beside it.

use crate::{
    core::{Core, Folder, commands, soon, words},
    group::join,
    workspace::{fetch, head},
};
use api::{
    ThreadId, accounts, artifacts,
    attachments::{self, LARGEST},
    branches,
    messages::{Artifact, File, Message, Part, PartParams},
    panel::{self, Requested, Revealed, Surface},
    turns::TurnStatus,
};
use flate2::read::GzDecoder;
use image::DynamicImage;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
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

/// The other conversation may be erased one day.
#[tokio::test]
async fn a_copy_quotes_what_it_has_itself() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/tool passed").await;
    core.turn(thread, "/run boite proof passed the-rest").await;
    let last = core.messages(thread).await.pop().unwrap().head.id;
    let fork = core.ask::<branches::Fork>(json!({ "threadId": thread, "messageId": last })).await.read().unwrap().id;
    for thread in [thread, fork] {
        let messages = core.messages(thread).await;
        let parts = messages.iter().flat_map(|message| &message.parts).map(|part| json!(part));
        let quoted: Vec<_> =
            parts.filter_map(|mut part| Some(part.get_mut("proofSource")?["messageId"].take())).collect();
        let is_there = |id: &Value| messages.iter().any(|message| json!(message.head.id) == *id);
        assert!(quoted.len() == 1 && is_there(&quoted[0]), "{quoted:?}");
    }
    core.stop().await;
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
    assert_eq!(menu.answer_paths, ["shots/menu 1.png"]);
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
    assert_eq!((small.mime_type.as_deref(), &*small.data), (Some("image/webp"), ""));
    assert!(small.url.is_some_and(|url| url.starts_with("/file/")) && small.bytes < outline.bytes);
    core.stop().await;
}

#[tokio::test]
async fn an_answer_ends_with_its_pictures() {
    let folder = Folder::new();
    let project = folder.path().join("project");
    let photo = b"\0\0\0\x18ftypmif1\0\0\0\0mif1avif";
    fs::write(project.join("photo.avif"), photo).unwrap();
    fs::write(project.join("other.avif"), [b"\0\0\0\x14", &photo[4..]].concat()).unwrap();
    fs::write(project.join("fake.png"), "words").unwrap();
    for at in 0..42 {
        DynamicImage::new_rgb8(2, 2).save(project.join(format!("{at}.png"))).unwrap();
    }
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let named = |names: &[String]| names.iter().map(|name| format!("![]({name})\n")).collect::<String>();
    let sources = async |core: &Core| {
        let shown = published(core, thread).await.into_iter().map(|(_, part)| match part {
            Part::Artifact(Artifact { source, .. }) => source.unwrap(),
            other => panic!("{other:?}"),
        });
        shown.collect::<Vec<_>>()
    };
    let failed = core.prompt(thread, "![](0.png)\n\n/fail").await;
    assert_eq!(core.finished(failed.id).await.status, TurnStatus::Error);
    assert_eq!(sources(&core).await, ["0.png"], "it came with its line, whatever became of the turn");

    core.turn(thread, &named(&["other.avif", "fake.png", "photo.avif"].map(String::from))).await;
    assert_eq!(sources(&core).await[1..], ["photo.avif"]);
    let many: Vec<_> = (0..42).map(|at| format!("{at}.png")).collect();
    core.turn(thread, &named(&many)).await;
    assert_eq!(sources(&core).await[2..], many[..40]);

    // From elsewhere on this machine, among other words, and before the last of its calls.
    let far = folder.path().join("a shot.png");
    DynamicImage::new_rgb8(2, 2).save(&far).unwrap();
    fs::write(folder.path().join("key.png"), "words").unwrap();
    let whole = far.to_string_lossy().replace('\\', "/");
    let lines =
        format!("Look:\n![Far]({whole})\n\nThis is ![one](1.png) of [two](2.png).\n\n![](../key.png)\n/tool ok\nDone.");
    core.turn(thread, &lines).await;
    let shown = sources(&core).await;
    let [seen, one, two] = &shown[42..] else { panic!("{shown:?}") };
    assert!(seen.ends_with("/a shot.png") && Path::new(seen).is_absolute(), "{seen}");
    assert_eq!([one, two], ["1.png", "2.png"]);

    let secret = core.incognito("echo").await;
    fs::copy(project.join("0.png"), Path::new(&secret.cwd).join("0.png")).unwrap();
    core.turn(secret.id, "![](0.png)").await;
    assert_eq!(published(&core, secret.id).await.len(), 0);
    core.stop().await;
}

/// The files that the answers of a conversation showed.
#[cfg(unix)]
async fn sources(core: &Core, thread: ThreadId) -> Vec<String> {
    let shown = published(core, thread).await.into_iter().filter_map(|(_, part)| match part {
        Part::Artifact(Artifact { source, .. }) => source,
        _ => None,
    });
    shown.collect()
}

#[cfg(unix)]
#[tokio::test]
async fn an_answer_that_is_cut_shows_what_came_after_its_line() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "![](late.png)\n/ask Go on?\n/shell kill -9 $PPID").await;
    let asked = core.hear::<api::questions::Asked>(|_| true).await.0;
    assert!(sources(&core, thread).await.is_empty(), "it is not there yet");
    DynamicImage::new_rgb8(2, 2).save(folder.path().join("project/late.png")).unwrap();
    core.reply(&asked, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Error);
    assert_eq!(sources(&core, thread).await, ["late.png"]);
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn the_lines_of_an_answer_share_what_a_turn_may_copy() {
    let folder = Folder::new();
    for name in ["one.png", "two.png"] {
        DynamicImage::new_rgb8(2, 2).save(folder.path().join("project").join(name)).unwrap();
    }
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "![](one.png)\n/ask Go on?\n![](two.png)").await;
    let asked = core.hear::<api::questions::Asked>(|_| true).await.0;
    assert_eq!(sources(&core, thread).await, ["one.png"]);
    // As if it had been a film of 256 MB.
    let heavy = "UPDATE parts SET head = json_set(head, '$.bytes', 268435456) WHERE head ->> 'source' = 'one.png'";
    assert_eq!(folder.journal().execute(heavy, ()).unwrap(), 1);
    core.reply(&asked, "yes").await;
    core.finished(turn.id).await;
    assert_eq!(sources(&core, thread).await, ["one.png"], "there is no room for the other");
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
    assert_eq!(packed(&core.url, &shown.url), whole);

    // Another agent is told which file to change.
    let second = json!({ "providerId": "echo", "label": "Second", "useDefaultLocation": true });
    let second = core.ask::<accounts::Add>(second).await.id;
    core.change(thread, json!({ "accountId": second })).await;
    let told = core.answer(thread, "make it blue").await;
    assert!(told.contains("[Inline view shown to the user: How it works, from flow.html"), "{told}");

    let block = core.call::<artifacts::Block>(params(json!({ "html": "<p>Drawn here</p>" }))).await;
    let again = core.call::<artifacts::Block>(params(json!({ "html": "<p>Drawn here</p>" }))).await;
    assert_eq!(block.url, again.url);
    assert!(fetch(&core.url, &block.url, "").1.contains("<p>Drawn here</p>"));
    assert_eq!(fetch(&core.url, "/view/none", "").0, "404");
    let empty = core.refused::<artifacts::Block>(json!({ "html": " " })).await;
    assert_eq!(
        (empty.code, &*empty.message),
        (api::code::REFUSED, "html: expected the page of a view block, at most 512 KB")
    );
    core.stop().await;
}

/// What a browser that reads gzip is given, once it is read.
fn packed(core: &str, path: &str) -> String {
    let host = core.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).unwrap();
    let asked =
        format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept-Encoding: gzip, br\r\n\r\n");
    stream.write_all(asked.as_bytes()).unwrap();
    let mut answer = vec![];
    stream.read_to_end(&mut answer).unwrap();
    let body = answer.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
    let head = String::from_utf8_lossy(&answer[..body]);
    assert!(head.contains("content-encoding: gzip") && head.contains("vary: accept-encoding"), "{head}");
    let mut whole = String::new();
    GzDecoder::new(&answer[body..]).read_to_string(&mut whole).unwrap();
    whole
}

#[tokio::test]
async fn a_page_that_is_cut_is_told_what_sticks_out() {
    let folder = Folder::new();
    let boxes = "<div class=\"flow  wide\" style=\"display:flex\">
        <div style=\"flex:none;width:200px\">a</div><div style=\"flex:none;width:200px\">b</div></div>
        <div style=\"overflow-x:auto\"><div style=\"width:2000px\">scrolls</div></div>";
    fs::write(folder.path().join("project/wide.html"), boxes).unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/run boite view wide.html").await;
    let said: String = core.messages(thread).await.iter().skip(1).map(|message| words(&message.parts)).collect();
    core.stop().await;
    // It is shown untried where there is no browser.
    if said.contains("checked: no, this machine has no browser") {
        return eprintln!("skipped: no browser on this machine");
    }
    for expected in ["at 330px wide the page is cut on the right", "<div> inside <div class=\"flow wide\"> ends "] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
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

    // Sixteen are open at once, and the ones somebody looks at stay.
    let mut others = vec![];
    for at in 0..16 {
        fs::write(project.join(format!("site/{at}.html")), "").unwrap();
        let page = json!({ "threadId": thread, "path": format!("site/{at}.html") });
        others.push(core.call::<artifacts::Preview>(params(page)).await.url);
        assert_eq!(core.call::<artifacts::Preview>(params(asked.clone())).await.url, opened.url);
    }
    let door = |url: &str| url["http://".len()..].split('/').next().unwrap().to_string();
    soon("the first one made room", async || TcpStream::connect(door(&others[0])).is_err()).await;
    TcpStream::connect(door(&others[1])).unwrap();

    let put_away = json!({ "threadId": thread });
    core.call::<api::threads::Archive>(params(put_away)).await;
    let port = origin.rsplit(':').next().unwrap();
    let door = format!("127.0.0.1:{port}");
    soon("nobody listens once it is put away", async || TcpStream::connect(&door).is_err()).await;
    core.stop().await;
}

/// A page is checked at the pace of whoever reads it: a video plays, and what a script throws is said.
#[tokio::test]
async fn a_check_waits_for_what_its_script_waits_for() {
    let folder = Folder::new();
    let project = folder.path().join("project");
    let clip = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/view-kit/before.webm");
    fs::copy(clip, project.join("clip.webm")).unwrap();
    fs::write(project.join("clip.html"), "<video src=\"clip.webm\" muted></video>").unwrap();
    let plays = "
        const video = document.querySelector('video');
        await video.play();
        while (video.currentTime < 0.3) await new Promise(requestAnimationFrame);
        return 'played';";
    fs::write(project.join("plays.js"), plays).unwrap();
    fs::write(project.join("throws.js"), "throw Error('nothing plays')").unwrap();
    fs::write(project.join("narrow.js"), "if (innerWidth < 400) throw Error('only narrow')").unwrap();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let lines = ["plays", "throws", "narrow"].map(|script| format!("view check clip.html --script {script}.js"));
    core.turn(thread, &commands(lines)).await;
    let said: String = core.messages(thread).await.iter().skip(1).map(|message| words(&message.parts)).collect();
    core.stop().await;
    if said.contains("no available browser") {
        return eprintln!("skipped: no browser on this machine");
    }
    for expected in [
        r#"result: 816px "played""#,
        r#"result: 330px "played""#,
        "error: check script at 816px: Error: nothing plays\n",
        "error: check script at 330px: Error: nothing plays\n",
        "error: check script at 330px: Error: only narrow\n",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    assert!(!said.contains("816px: Error: only narrow"), "{said}");
}
