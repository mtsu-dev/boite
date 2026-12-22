//! The browser of a conversation, with a real Chrome that has no window, on pages this test serves. What a person or an
//! agent sees of it, not how it is driven.

use crate::core::{Core, Folder, PATIENCE};
use api::{
    ThreadId,
    browser::{self, Action, Changed, Command as Act, CommandParams, Reply, Status, StatusParams},
    questions,
    threads::{Archive, ArchiveParams},
    turns::Finished,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, net::TcpStream as Tcp, process::Command, time::timeout};
use yawc::{Frame, OpCode, Options, WebSocket};

/// A core with a browser, or `None` on a machine that has none.
async fn start(folder: &Folder) -> Option<Core> {
    let mut env = vec![("HOME", folder.path().to_string_lossy().into_owned())];
    // One made for tests, before the one of a person.
    env.extend(
        host::locate("chrome-headless-shell").map(|path| ("BOITE_BROWSER", path.to_string_lossy().into_owned())),
    );
    let core = Core::start_with(folder, env).await;
    let thread_id = core.thread(folder).await.id;
    if core.call::<Status>(StatusParams { thread_id }).await.available {
        return Some(core);
    }
    println!("skipped: no Chrome on this machine");
    None
}

const FORM: &str = r#"<!doctype html><title>Form</title>
<h1>Sign up</h1>
<label>Name <input id="name"></label>
<label><input type="checkbox" id="news"> News</label>
<select id="size" aria-label="Size"><option>Small</option><option value="l">Large</option></select>
<button id="save">Save</button>
<a href="/second">Second page</a>
<div style="height: 3000px"></div><button id="low" onclick="document.title = 'Low'">Far below</button>
<p id="said"></p>
<script>
  console.warn('hello', { from: 'the page' });
  save.onclick = async () => {
    const asked = await fetch('/save', { method: 'POST', body: JSON.stringify({ name: document.getElementById('name').value, news: news.checked, size: size.value }) });
    said.textContent = 'Saved ' + (await asked.json()).name;
  };
</script>"#;

/// Its button is the whole left half, its fields are on the right.
const LIVE: &str = r#"<!doctype html><title>Live</title><style>body { margin: 0 } * { position: fixed; left: 50%; width: 40%; height: 20% }</style>
<body style="position: static; width: auto; height: auto"><button style="left: 0; width: 50%; height: 100%" onclick="this.style.background = 'red'; document.title = 'Clicked'">Click</button>
<input style="top: 0"><select style="top: 40%"><option>One<option>Two</select>"#;

/// It holds a page of another site, which Chrome runs in a process of its own.
const AROUND: &str = r#"<!doctype html><title>Around</title>
<button onclick="window.open('/second')">Open a window</button>
<button onclick="document.title = 'Said ' + prompt('Who is it?')">Ask</button>
<button onclick="document.cookie = 'who=Ada'">Sign in</button>
<a href="/notes">Notes</a>
<a href="/client">Client</a>
<iframe id="inner" title="Inside"></iframe>
<script>inner.src = `http://localhost:${location.port}/inside`</script>"#;
const INSIDE: &str =
    r#"<label>Code <input oninput="said.textContent = 'Typed ' + this.value"></label><p id="said"></p>"#;
const NAPS: &str = r#"<!doctype html><title>Up</title><script>
  document.addEventListener('freeze', () => document.title = 'Asleep');
  document.addEventListener('resume', () => document.title = 'Awake');
</script>"#;
const NOTES: &str = "#!/bin/sh\necho hello\n";

/// Serves the pages of a test, and gives their address.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    address
}

fn answer(mut stream: TcpStream) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (status, kind, body) = match first.split(' ').nth(1)? {
        "/form" => ("200 OK", "text/html", FORM.into()),
        "/live" => ("200 OK", "text/html", LIVE.into()),
        "/second" => ("200 OK", "text/html", b"<title>Second</title><h1>Second</h1>".to_vec()),
        "/around" => ("200 OK", "text/html", AROUND.into()),
        "/inside" => ("200 OK", "text/html", INSIDE.into()),
        "/naps" => ("200 OK", "text/html", NAPS.into()),
        "/notes" => ("200 OK", "text/plain\r\nContent-Disposition: attachment; filename=\"notes.txt\"", NOTES.into()),
        "/client" => {
            let kind = "application/json\r\nContent-Disposition: attachment; filename=\"client.json\"";
            ("200 OK", kind, br#"{"client_secret":"GOCSPX-abcdefgh1234"}"#.to_vec())
        }
        "/save" => ("200 OK", "application/json", body),
        _ => ("404 Not Found", "text/html", b"<title>Nothing</title>".to_vec()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(&[head.as_bytes(), &body].concat()).ok()
}

/// `boite browser` as the owner types it for a conversation, in the folder of the test.
struct Typed<'a> {
    folder: &'a Folder,
    thread: ThreadId,
}

impl Typed<'_> {
    async fn run(&self, words: &[&str], input: &str) -> Result<String, String> {
        self.boite("browser", words, input).await
    }

    async fn boite(&self, first: &str, words: &[&str], input: &str) -> Result<String, String> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
        for name in [api::agent::env::URL, api::agent::env::TOKEN, api::agent::env::THREAD] {
            command.env_remove(name);
        }
        command.arg(first).args(["--thread", &self.thread.to_string()]).args(words);
        command.env("BOITE_DATA_DIR", self.folder.data()).current_dir(self.folder.path()).kill_on_drop(true);
        let mut running = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        running.stdin.take().unwrap().write_all(input.as_bytes()).await.unwrap();
        let ran = timeout(PATIENCE, running.wait_with_output()).await.expect("a command ends").unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().trim_end().to_string();
        let (said, error) = (text(ran.stdout), text(ran.stderr));
        if ran.status.success() { Ok(said) } else { Err(format!("{said}\n{error}")) }
    }

    async fn say(&self, words: &[&str]) -> String {
        self.run(words, "").await.unwrap_or_else(|error| panic!("{words:?}: {error}"))
    }
}

/// The ref of the line that says `what`.
fn target(snapshot: &str, what: &str) -> String {
    let line = snapshot.lines().find(|line| line.contains(what)).unwrap_or_else(|| panic!("{what} in {snapshot}"));
    format!("@{}", line.split("[ref=").nth(1).unwrap().split(']').next().unwrap())
}

#[tokio::test]
async fn an_agent_fills_a_form_and_reads_what_came_of_it() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });

    let page = typed.say(&["open", &format!("{site}/form")]).await;
    assert!(page.starts_with(&format!("✓ Form\n  {site}/form\npage (snapshot -i):\n")), "{page}");
    let [name, news, size, save, low] =
        ["textbox \"Name\"", "checkbox \"News\"", "combobox \"Size\"", "button \"Save\"", "button \"Far below\""]
            .map(|what| target(&page, what));
    let filled = typed.say(&["fill", &name, "Ada", "--json"]).await;
    assert!(filled.starts_with("✓ Done\n") && filled.contains("Ada --json"), "{filled}");
    typed.say(&["fill", "-q", &name, "Ada"]).await;
    assert_eq!(typed.say(&["check", "-q", &news]).await, "✓ Done");
    assert!(typed.say(&["select", &size, "Large"]).await.starts_with("✓ Selected Large\n"));
    // The click is over once the page has what it asked its server for.
    let saved = typed.say(&["click", &save]).await;
    assert!(saved.starts_with("✓ Done"), "{saved}");
    assert_eq!(typed.say(&["get", "text", "#said"]).await, "Saved Ada");
    assert_eq!(typed.say(&["click", &save]).await, "✓ Done\n  the page did not change");
    // One that is out of sight is brought there first.
    let below = typed.say(&["click", "-q", &low]).await;
    assert_eq!(typed.say(&["get", "title"]).await, "Low", "{below}");

    let calls = typed.say(&["network", "--filter", "save"]).await;
    let id = calls.split("  ").next().unwrap();
    assert!(calls.contains("POST  200  fetch  ") && calls.contains(&format!("{site}/save\n")), "{calls}");
    let call = typed.say(&["network", id]).await;
    let sent = r#"{"name":"Ada","news":true,"size":"l"}"#;
    assert!(call.contains(&format!("request body:\n  {sent}\n")) && call.contains("  await page.fetch("), "{call}");
    assert!(typed.say(&["diagnostics"]).await.contains("hello Object"));

    let shot = |words: &'static [&'static str]| typed.say(words);
    let (first, second) = (shot(&["screenshot", "page.png"]).await, shot(&["screenshot", "page.png"]).await);
    assert!(first.ends_with("page.png") && second.ends_with("page (2).png"), "{first} {second}");
    assert!(std::fs::read(second).unwrap().starts_with(b"\x89PNG"));

    let second = typed.say(&["click", "text=Second page"]).await;
    assert!(second.starts_with(&format!("✓ Second\n  {site}/second\n")), "{second}");
    assert!(typed.say(&["back", "-q"]).await.starts_with("✓ Form\n"));
    let refused = typed.run(&["click", "#nowhere"], "").await.unwrap_err();
    assert!(refused.contains("#nowhere"), "{refused}");
    let missing = typed.say(&["open", "-q", &format!("{site}/missing")]).await;
    assert!(missing.contains("404"), "{missing}");
    core.stop().await;
}

#[tokio::test]
async fn a_question_shows_the_page_it_is_about() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let turn = core.prompt(typed.thread, "hello").await;
    core.finished(turn.id).await;
    let secret = typed.boite("ask", &["Sign in?", "--open", "https://ada:pass@a.dev"], "").await.unwrap_err();
    assert!(secret.contains("a user name or password"), "{secret}");
    let page = format!("{site}/second");
    typed.boite("ask", &["Sign in?", "Signed in", "Skip", "--open", &page], "").await.unwrap();
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    assert_eq!(asked.open.map(|page| page.url), Some(page.clone()));

    let open = questions::SkipParams { thread_id: typed.thread, question_id: asked.id };
    let first = core.call::<questions::OpenPage>(open).await.tab_id;
    let shown = core.hear::<Changed>(|changed| changed.tabs.iter().any(|tab| tab.title == "Second")).await;
    assert_eq!(shown.tabs.iter().map(|tab| Some(&tab.tab_id)).collect::<Vec<_>>(), [first.as_ref()]);
    // The sign-in leads elsewhere, and the agent works in another tab.
    typed.say(&["open", "-q", &format!("{site}/form")]).await;
    let command = CommandParams {
        thread_id: typed.thread,
        tab_id: first.clone(),
        action: Action::Navigate { url: format!("{site}/around") },
    };
    core.call::<Act>(command).await;
    typed.say(&["open", "-q", &page]).await;
    assert_eq!(core.call::<questions::OpenPage>(open).await.tab_id, first);
    core.call::<questions::Skip>(open).await;
    let over = core.client.call::<questions::OpenPage>(&open).await.unwrap_err();
    assert!(over.message.contains("is not a pending question with a page"), "{}", over.message);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_puts_a_page_before_the_eyes_of_a_person() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, thread) = (serve(), core.thread(&folder).await.id);
    core.prompt(thread, &format!("/run boite browse {site}/form\n/run boite browse {site}/second")).await;
    let shown = core.hear::<Changed>(|changed| changed.show && changed.tabs.len() == 2).await;
    let titles: Vec<_> = shown.tabs.iter().map(|tab| (&*tab.title, tab.active)).collect();
    assert_eq!((shown.thread_id, &titles[..]), (thread, &[("Form", false), ("Second", true)][..]));
    core.hear::<Finished>(|_| true).await;
    let said = core.last_words(thread).await;
    assert_eq!(said.matches("shown: yes").count(), 2, "{said}");
    core.stop().await;
}

/// The id of the download that an action began.
fn download(said: &str) -> String {
    format!("dl-{}", &said.split("dl-").nth(1).unwrap_or_else(|| panic!("{said}"))[..12])
}

#[tokio::test]
async fn an_agent_uses_what_a_page_opens_asks_and_downloads() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let page = typed.say(&["open", &format!("{site}/around")]).await;
    let code = target(&page, "textbox \"Code\"");
    assert!(code.starts_with("@f1e"), "{page}");
    let typed_in = typed.say(&["fill", &code, "1234"]).await;
    assert!(typed_in.starts_with("✓ Done"), "{typed_in}");
    assert!(typed.say(&["snapshot"]).await.contains("Typed 1234"));
    // A frame that comes to a page of the same site leaves the process it had.
    let back = "new Promise(done => { inner.onload = () => done('back'); inner.src = '/second' })";
    assert_eq!(typed.say(&["eval", back]).await, "back");
    let page = typed.say(&["snapshot"]).await;
    assert!(page.contains("heading \"Second\""), "{page}");

    typed.say(&["dialog", "accept", "Grace"]).await;
    let asked = typed.say(&["click", "-q", "text=Ask"]).await;
    assert!(asked.contains("prompt \"Who is it?\" accepted with \"Grace\""), "{asked}");
    assert_eq!(typed.say(&["get", "title"]).await, "Said Grace");

    typed.say(&["click", "-q", "text=Sign in"]).await;
    typed.say(&["click", "-q", "text=Open a window"]).await;
    let is_open = |changed: &Changed| changed.tabs.iter().any(|tab| tab.active && tab.title == "Second");
    core.hear::<Changed>(is_open).await;
    assert_eq!(typed.say(&["get", "title"]).await, "Second");
    typed.say(&["close"]).await;

    let began = typed.say(&["click", "-q", "text=Notes"]).await;
    let id = download(&began);
    let done = typed.say(&["download", "wait", &id]).await;
    assert!(done.contains("done  21 B  notes.txt  script") && done.contains("its bytes are a script"), "{done}");
    let refused = typed.run(&["download", "save", &id, "../notes.txt"], "").await.unwrap_err();
    assert!(refused.contains("in this folder or under it"), "{refused}");
    typed.say(&["download", "save", &id]).await;
    assert_eq!(std::fs::read_to_string(folder.path().join("notes.txt")).unwrap(), NOTES);
    assert_eq!(typed.say(&["downloads"]).await, "no download in this conversation");

    let id = download(&typed.say(&["click", "-q", "text=Client"]).await);
    let sealed = typed.say(&["download", "wait", &id]).await;
    assert!(sealed.contains("no agent reads") && !sealed.contains("GOCSPX"), "{sealed}");
    typed.run(&["download", "save", &id], "").await.unwrap_err();
    core.stop().await;

    // A cookie that ends with the browser is most often a sign-in, and a person signs in once.
    let core = start(&folder).await.unwrap();
    typed.say(&["open", "-q", &format!("{site}/second")]).await;
    assert_eq!(typed.say(&["eval", "document.cookie"]).await, "who=Ada");
    core.stop().await;
}

#[tokio::test]
async fn a_tab_that_nobody_uses_sleeps() {
    let folder = Folder::new();
    let Some(program) = host::locate("chrome-headless-shell").or_else(|| ::browser::find().ok()) else {
        return println!("skipped: no Chrome on this machine");
    };
    let (told, _heard) = tokio::sync::mpsc::unbounded_channel();
    let profile = folder.path().join("profile");
    let chrome = ::browser::Chrome::start(&program, &profile, folder.path(), |agent| agent, told).await.unwrap();
    let tab = chrome.open().await.unwrap();
    tab.go(&format!("{}/naps", serve())).await.unwrap();
    let mut page = tab.changes();
    let (dozing, seen) = (tab.clone(), tab.changes());
    // Once it slept, it is not to sleep again before its title is read.
    let patience = move || if seen.borrow().title == "Asleep" { PATIENCE } else { Duration::from_millis(50) };
    tokio::spawn(async move { dozing.doze(patience).await });
    timeout(PATIENCE, page.wait_for(|page| page.title == "Asleep")).await.expect("it sleeps").unwrap();
    let title = serde_json::from_value(json!({ "kind": "get", "what": "title" })).unwrap();
    assert_eq!(::browser::act(&tab, &title).await.unwrap().value, Some("Awake".into()));
    chrome.end().await;
}

#[tokio::test]
async fn a_script_does_many_steps_in_one_call() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let script = r#"
      const [site, ...names] = args;
      await page.open(site + '/form');
      const said = [];
      for (const name of names) {
        await page.fill('#name', name);
        await page.click('text=Save');
        await page.wait({ fn: `said.textContent === 'Saved ${name}'` });
        said.push(await page.get('text', '#said'));
      }
      console.log('half way', said);
      const { json } = await page.fetch('/save', { method: 'POST', body: JSON.stringify({ sum: await page.eval((a, b) => a + b, 1, 2) }) });
      return { said, sum: json.sum };
    "#;
    let ran = typed.run(&["run", "-", &site, "Ada", "Grace"], script).await.unwrap();
    let (told, returned) = ran.split_once("{\n").unwrap();
    assert_eq!(told, format!("> open {site}/form\n✓ Form\n  {site}/form\nhalf way [\"Saved Ada\",\"Saved Grace\"]\n"));
    let returned: Value = serde_json::from_str(&format!("{{{returned}")).unwrap();
    assert_eq!(returned, json!({ "said": ["Saved Ada", "Saved Grace"], "sum": 3 }));

    let failed = typed.run(&["run", "-"], "await page.get('title')\nawait page.click('#nowhere')").await.unwrap_err();
    assert!(failed.starts_with("✗ step 2, click #nowhere: "), "{failed}");
    assert!(failed.contains(&format!("\npage now: Form  {site}/form\n")), "{failed}");
    assert!(failed.ends_with("\nerror: browser run stopped at step 2, click #nowhere"), "{failed}");
    let wrong = typed.run(&["run", "-"], "let a = 1\nnothing.here()").await.unwrap_err();
    assert!(wrong.contains("script.js line 2: nothing is not defined"), "{wrong}");
    core.stop().await;
}

/// A tab as the panel of a person shows it.
struct Panel<'a> {
    core: &'a Core,
    thread: ThreadId,
    socket: WebSocket<Tcp>,
    page: browser::Page,
}

impl<'a> Panel<'a> {
    async fn open(core: &'a Core, thread_id: ThreadId) -> Self {
        let asked = json!({ "threadId": thread_id, "maxWidth": 640 });
        let path = core.call::<browser::Stream>(serde_json::from_value(asked).unwrap()).await.path;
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
    }

    async fn until(&mut self, met: impl Fn(&browser::Page) -> bool) {
        while !met(&self.page) {
            match Self::next(&mut self.socket).await.expect("the tab is open") {
                Ok(page) => self.page = page,
                Err(_) => self.socket.send(Frame::text(r#"{"type":"ack"}"#)).await.unwrap(),
            }
        }
    }

    async fn try_input(&self, id: &str, mut input: Value) -> Result<browser::InputAnswer, String> {
        if input["kind"] == "tap" || input["kind"] == "choose" {
            (input["width"], input["height"]) = (self.page.width.into(), self.page.height.into());
        }
        let params = json!({ "threadId": self.thread, "frameId": id, "input": input });
        let params = serde_json::from_value(params).unwrap();
        self.core.client.call::<browser::Input>(&params).await.map_err(|problem| problem.message)
    }

    async fn input(&self, input: Value) -> browser::InputAnswer {
        self.try_input(&self.page.id, input).await.unwrap()
    }
}

async fn act(core: &Core, thread_id: ThreadId, action: Value) -> Result<Reply, String> {
    let params = CommandParams { thread_id, tab_id: None, action: serde_json::from_value(action).unwrap() };
    core.client.call::<Act>(&params).await.map_err(|problem| problem.message)
}

#[tokio::test]
async fn a_person_watches_a_tab_and_acts_in_it() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, thread) = (serve(), core.thread(&folder).await.id);
    act(&core, thread, json!({ "kind": "open", "url": format!("{site}/live") })).await.unwrap();
    let mut panel = Panel::open(&core, thread).await;
    let first = panel.page.clone();
    assert_eq!((first.title.as_str(), first.width, first.sizing), ("Live", 1280, browser::Sizing::Free));

    panel.input(json!({ "kind": "tap", "x": 0.2, "y": 0.5 })).await;
    panel.picture().await;
    panel.until(|page| page.title == "Clicked").await;
    panel.input(json!({ "kind": "tap", "x": 0.7, "y": 0.1 })).await;
    panel.input(json!({ "kind": "text", "text": "héllo" })).await;
    panel.input(json!({ "kind": "select-all" })).await;
    let selected = json!({ "threadId": thread, "frameId": panel.page.id });
    let selected = core.call::<browser::Selection>(serde_json::from_value(selected).unwrap()).await;
    assert_eq!(selected.text, "héllo");
    // Chrome opens a list in a window of its own, so the panel draws it.
    let list = panel.input(json!({ "kind": "tap", "x": 0.7, "y": 0.5 })).await.picker.unwrap();
    assert_eq!((list.selected, list.options[1].label.as_str()), (0, "Two"));
    panel.input(json!({ "kind": "choose", "x": 0.7, "y": 0.5, "index": 1, "label": "Two" })).await;
    let chosen = act(&core, thread, json!({ "kind": "get", "what": "value", "selector": "select" })).await.unwrap();
    assert_eq!(chosen.value, Some("Two".into()));

    // The agent keeps its hands off a page that a person uses.
    let refused = act(&core, thread, json!({ "kind": "press", "key": "a" })).await.unwrap_err();
    assert!(refused.contains("The user is using browser tab"), "{refused}");

    panel.input(json!({ "kind": "viewport", "width": 500, "height": 700, "fit": true })).await;
    panel.until(|page| page.width == 500).await;
    assert_eq!((panel.page.height, panel.page.sizing), (700, browser::Sizing::Fit));
    let asked = |after: Option<&str>| {
        serde_json::from_value(json!({ "threadId": thread, "maxWidth": 320, "after": after })).unwrap()
    };
    let browser::FrameAnswer::New(one) = core.call::<browser::Frame>(asked(None)).await else { panic!("a picture") };
    let same = core.call::<browser::Frame>(asked(Some(&one.page.id))).await;
    assert!(matches!(same, browser::FrameAnswer::Same { id, .. } if id == one.page.id));

    let old = panel.page.id.clone();
    panel.input(json!({ "kind": "navigate", "url": format!("{site}/second") })).await;
    panel.until(|page| page.title == "Second").await;
    let refused = panel.try_input(&old, json!({ "kind": "tap", "x": 0.1, "y": 0.1 })).await.unwrap_err();
    assert!(refused.contains("page changed"), "{refused}");
    act(&core, thread, json!({ "kind": "close", "manual": true })).await.unwrap();
    while Panel::next(&mut panel.socket).await.is_some() {}
    core.stop().await;
}

/// The programs that hold the profiles of a data folder.
#[cfg(target_os = "linux")]
fn browsers(folder: &Folder) -> Vec<String> {
    let profile = format!("--user-data-dir={}", folder.data().join("browser").display());
    let processes = std::fs::read_dir("/proc").unwrap().flatten().map(|entry| entry.file_name().into_string().unwrap());
    let holds = |pid: &String| {
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        String::from_utf8_lossy(&line).contains(&profile)
    };
    processes.filter(|name| name.parse::<u32>().is_ok()).filter(holds).collect()
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_tab_is_of_its_conversation_and_ends_with_the_core() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let site = serve();
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    let turn = core.prompt(one, &format!("/run boite browser open -q {site}/second")).await;
    core.finished(turn.id).await;
    let last = core.last_words(one).await;
    assert!(last.contains("✓ Second"), "{last}");
    let shown = core.call::<Status>(StatusParams { thread_id: one }).await;
    let [tab] = &shown.tabs[..] else { panic!("{shown:?}") };
    assert_eq!((shown.live, tab.active, tab.title.as_str()), (true, true, "Second"));

    let refused = Typed { folder: &folder, thread: other }.run(&["get", "title", "--tab", &tab.tab_id], "").await;
    assert!(refused.unwrap_err().contains("no tab"));
    assert!(!core.call::<Status>(StatusParams { thread_id: other }).await.live);
    core.call::<Archive>(ArchiveParams { thread_id: one, archived: None, only_if_idle: false }).await;
    core.hear::<Changed>(|changed| changed.thread_id == one && !changed.live).await;

    let running = browsers(&folder);
    assert!(!running.is_empty());
    core.crash().await;
    for pid in running {
        // It returns when that program is gone.
        let gone = Command::new("tail").args([&format!("--pid={pid}"), "-f", "/dev/null"]).status();
        timeout(PATIENCE, gone).await.expect("a browser ends with its core").unwrap();
    }
}
