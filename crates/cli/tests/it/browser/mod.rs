//! The browser of a conversation, with a real Chrome that has no window, on pages this test serves. What a person or an
//! agent sees of it, not how it is driven.

mod boiteos;
mod frames;
mod host;
mod kept;
mod mouse;
mod named;
mod pages;
mod panel;
mod profiles;
mod reads;
mod scripts;

use crate::core::{Core, Folder, PATIENCE, runs, soon};
use api::{
    ThreadId,
    browser::{self, Action, Changed, Command as Act, CommandParams, Status},
    questions,
    threads::{Archive, ArchiveParams, ThreadParams},
    turns::Finished,
};

use pages::NOTES;
pub use pages::serve;
use serde_json::{Value, json};
use std::{
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

/// A core with a browser, or `None` on a machine that has none.
async fn start(folder: &Folder) -> Option<Core> {
    start_with(folder, []).await
}

pub async fn start_with<const N: usize>(folder: &Folder, own: [(&str, String); N]) -> Option<Core> {
    let mut env = vec![("HOME", folder.path().to_string_lossy().into_owned())];
    // One made for tests, before the one of a person.
    env.extend(
        ::host::locate("chrome-headless-shell").map(|path| ("BOITE_BROWSER", path.to_string_lossy().into_owned())),
    );
    env.extend(own);
    let core = Core::start_with(folder, env).await;
    let thread_id = core.thread(folder).await.id;
    if core.call::<Status>(ThreadParams { thread_id }).await.available {
        return Some(core);
    }
    println!("skipped: no Chrome on this machine");
    None
}

/// `boite browser` as the owner types it for a conversation, in the folder of the test.
pub struct Typed<'a> {
    pub folder: &'a Folder,
    pub thread: ThreadId,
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

    pub async fn say(&self, words: &[&str]) -> String {
        self.run(words, "").await.unwrap_or_else(|error| panic!("{words:?}: {error}"))
    }

    /// The id of the one download, which a click on this begins. On a slow machine the click is answered before that.
    pub async fn downloads(&self, text: &str) -> String {
        let mut said = self.say(&["click", "-q", &format!("text={text}")]).await;
        soon("the download begins", async || {
            if !said.contains("dl-") {
                said = self.say(&["downloads"]).await;
            }
            said.contains("dl-")
        })
        .await;
        format!("dl-{}", &said.split("dl-").nth(1).unwrap()[..12])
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
    let began = typed.say(&["network"]).await;
    assert!(began.starts_with("capturing this tab's calls from now on"), "{began}");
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

    assert!(typed.say(&["screenshot", "page.png"]).await.ends_with("page.png"));
    assert!(std::fs::read(folder.path().join("page.png")).unwrap().starts_with(b"\x89PNG"));
    let again = typed.run(&["screenshot", "page.png"], "").await.unwrap_err();
    assert!(again.contains("page.png already exists; give another path"), "{again}");

    let second = typed.say(&["click", "text=Second page"]).await;
    assert!(second.starts_with(&format!("✓ Second\n  {site}/second\n")), "{second}");
    assert!(typed.say(&["back", "-q"]).await.starts_with("✓ Form\n"));
    let refused = typed.run(&["click", "#nowhere"], "").await.unwrap_err();
    assert!(refused.contains("selector must match exactly one element; matched 0"), "{refused}");
    let missing = typed.say(&["open", "-q", &format!("{site}/missing")]).await;
    assert!(missing.contains("404"), "{missing}");
    core.stop().await;
}

#[tokio::test]
async fn a_question_shows_the_page_it_is_about() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    core.turn(typed.thread, "hello").await;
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
        script: None,
        action: Action::Navigate { url: format!("{site}/around") },
        boiteos: None,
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

#[tokio::test]
async fn an_agent_uses_what_a_page_opens_asks_and_downloads() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let page = typed.say(&["open", &format!("{site}/around")]).await;
    let code = target(&page, "textbox \"Code\"");
    assert!(code.starts_with("@e1") && code.len() == 7, "{page}");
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
    let next = typed.say(&["dialog", "status"]).await;
    assert!(next.contains(r#""next": "accept""#) && next.contains(r#""value": "Grace""#), "{next}");
    // What a page asks later is nobody's to confirm by accident.
    typed.say(&["eval", "setTimeout(() => document.title = 'Later ' + confirm('Really?'), 500); 1"]).await;
    core.hear::<Changed>(|changed| changed.tabs.iter().any(|tab| tab.title == "Later false")).await;
    assert_eq!(typed.say(&["dialog", "status"]).await, next);
    assert!(typed.say(&["diagnostics"]).await.contains("confirm dialog: Really?"));

    typed.say(&["click", "-q", "text=Sign in"]).await;
    typed.say(&["click", "-q", "text=Open a window"]).await;
    let is_open = |changed: &Changed| changed.tabs.iter().any(|tab| tab.active && tab.title == "Second");
    core.hear::<Changed>(is_open).await;
    assert_eq!(typed.say(&["get", "title"]).await, "Second");
    typed.say(&["close"]).await;
    // Its address is known before the site answers.
    typed.say(&["eval", "window.open('/slow', 'other') !== null"]).await;
    let waits =
        |tab: &browser::Tab| tab.active && tab.url.ends_with("/slow") && tab.health.is_some_and(|it| it.loading);
    core.hear::<Changed>(|changed| changed.tabs.iter().any(waits)).await;
    typed.say(&["close"]).await;

    let id = typed.downloads("Notes").await;
    let done = typed.say(&["download", "wait", &id]).await;
    assert!(done.contains("done  21 B  notes.txt  script") && done.contains("its bytes are a script"), "{done}");
    let refused = typed.run(&["download", "save", &id, "../notes.txt"], "").await.unwrap_err();
    assert!(refused.contains("a download is saved under the working directory "), "{refused}");
    typed.say(&["download", "save", &id]).await;
    assert_eq!(std::fs::read_to_string(folder.path().join("notes.txt")).unwrap(), NOTES);
    assert_eq!(typed.say(&["downloads"]).await, "no download in this conversation");

    let id = typed.downloads("Client").await;
    typed.say(&["download", "wait", &id]).await;
    let sealed = typed.run(&["download", "save", &id], "").await.unwrap_err();
    assert!(sealed.contains("holds a Google OAuth client, which no agent reads"), "{sealed}");
    assert!(!folder.path().join("client.json").exists());
    core.stop().await;

    // A cookie that ends with the browser is most often a sign-in, and a person signs in once.
    let core = start(&folder).await.unwrap();
    typed.say(&["open", "-q", &format!("{site}/second")]).await;
    assert_eq!(typed.say(&["eval", "document.cookie"]).await, "who=Ada");
    core.stop().await;
}

#[tokio::test]
async fn one_that_quits_as_it_starts_is_told_with_its_last_words() {
    let folder = Folder::new();
    // Neither knows the words that a browser is started with.
    let program = if cfg!(windows) { r"C:\Windows\System32\where.exe" } else { "/bin/sh" };
    let (told, _heard) = tokio::sync::mpsc::unbounded_channel();
    let profile = folder.path().join("profile");
    let started = ::browser::Chrome::start(program.as_ref(), &profile, folder.path(), |agent| agent, told).await;
    let said = format!("{:#}", started.err().unwrap());
    let begins = format!("{program} exited while starting (exit ");
    let holds = ": 2); another process may hold its profile folder. It last wrote: ";
    assert!(said.starts_with(&begins) && said.contains(holds), "{said}");
}

#[tokio::test]
async fn a_tab_that_nobody_uses_sleeps() {
    let folder = Folder::new();
    let Some(program) = ::host::locate("chrome-headless-shell").or_else(|| ::browser::find().ok()) else {
        return println!("skipped: no Chrome on this machine");
    };
    let (told, _heard) = tokio::sync::mpsc::unbounded_channel();
    let profile = folder.path().join("profile");
    let chrome = ::browser::Chrome::start(&program, &profile, folder.path(), |agent| agent, told).await.unwrap();
    let tab = chrome.open().await.unwrap();
    tab.go(&format!("{}/naps", serve())).await.unwrap();
    let mut page = tab.changes();
    let (dozing, may_sleep) = (tab.clone(), Arc::new(AtomicBool::new(true)));
    // Read each time somebody used the tab. A slow machine is not to have it sleep before its title is read.
    let may = may_sleep.clone();
    let patience = move || if may.load(Relaxed) { Duration::from_millis(50) } else { PATIENCE };
    ::host::task::spawn(async move { dozing.doze(patience).await });
    timeout(PATIENCE, page.wait_for(|page| page.title == "Asleep")).await.expect("it sleeps").unwrap();
    let title = serde_json::from_value(json!({ "kind": "get", "what": "title" })).unwrap();
    may_sleep.store(false, Relaxed);
    tab.wake().await.unwrap();
    assert_eq!(::browser::act(&tab, &title).await.unwrap().value, Some("Awake".into()));
    timeout(PATIENCE, page.wait_for(|page| page.title == "Awake")).await.expect("its title is heard").unwrap();
    // Asleep once more, it gives its memory back, and loads again for whoever comes.
    may_sleep.store(true, Relaxed);
    tab.wake().await.unwrap();
    soon("it sleeps again", async || tab.sleeps_since().is_some()).await;
    may_sleep.store(false, Relaxed);
    tab.unload().await;
    assert!(page.borrow_and_update().crashed && tab.sleeps_since().is_none());
    tab.wake().await.unwrap();
    timeout(PATIENCE, page.wait_for(|page| page.title == "Up")).await.expect("it loads again").unwrap();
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

    // Its own page has no sign-in of the profile its tabs are in.
    let script = r#"
      await page.eval(() => { document.cookie = 'who=Ada; SameSite=None; Secure' });
      const own = await fetch(args[0] + '/who', { credentials: 'include' });
      return { tab: (await page.fetch('/who')).text, own: await own.text() };
    "#;
    let ran: Value = serde_json::from_str(&typed.run(&["run", "-", &site], script).await.unwrap()).unwrap();
    assert_eq!(ran, json!({ "tab": "who=Ada", "own": "" }));

    let failed = typed.run(&["run", "-"], "await page.get('title')\nawait page.click('#nowhere')").await.unwrap_err();
    assert!(failed.starts_with("✗ step 2, click #nowhere: "), "{failed}");
    assert!(failed.contains(&format!("\npage now: Form  {site}/form\n")), "{failed}");
    assert!(failed.ends_with("\nerror: browser run stopped at step 2, click #nowhere"), "{failed}");
    let wrong = typed.run(&["run", "-"], "let a = 1\nnothing.here()").await.unwrap_err();
    assert!(wrong.contains("stdin.js line 2: nothing is not defined"), "{wrong}");
    core.stop().await;
}

/// The programs that hold the profiles of a data folder.
fn browsers(folder: &Folder) -> Vec<u32> {
    programs(folder, "")
}

/// Those of them that were started with this too.
fn programs(folder: &Folder, with: &str) -> Vec<u32> {
    let profile = format!("--user-data-dir={}", folder.data().join("browser").display());
    let every = "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId) $($_.CommandLine)\" }";
    let (program, args) = match cfg!(windows) {
        true => ("powershell", vec!["-NoProfile", "-Command", every]),
        false => ("ps", vec!["-axww", "-opid=,command="]),
    };
    let said = std::process::Command::new(program).args(args).output().unwrap().stdout;
    let lines = String::from_utf8_lossy(&said).into_owned();
    let is_one = |line: &str| line.contains(&profile) && line.contains(with);
    let holds = |line: &str| is_one(line).then(|| line.trim().split(' ').next()?.parse().ok()).flatten();
    lines.lines().filter_map(holds).collect()
}

#[tokio::test]
async fn a_tab_is_of_its_conversation_and_ends_with_the_core() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let site = serve();
    let [one, other] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.turn(one, &format!("/run boite browser open -q {site}/second")).await;
    let last = core.last_words(one).await;
    assert!(last.contains("✓ Second"), "{last}");
    let shown = core.call::<Status>(ThreadParams { thread_id: one }).await;
    let [tab] = &shown.tabs[..] else { panic!("{shown:?}") };
    assert_eq!((shown.live, tab.active, tab.title.as_str()), (true, true, "Second"));

    let refused = Typed { folder: &folder, thread: other }.run(&["get", "title", "--tab", &tab.tab_id], "").await;
    assert!(refused.unwrap_err().contains("no browser tab"));
    assert!(!core.call::<Status>(ThreadParams { thread_id: other }).await.live);
    core.call::<Archive>(ArchiveParams { thread_id: one, archived: None, only_if_idle: false }).await;
    core.hear::<Changed>(|changed| changed.thread_id == one && !changed.live).await;

    let running = browsers(&folder);
    assert!(!running.is_empty());
    core.crash().await;
    soon("a browser ends with its core", async || !running.iter().any(|pid| runs(*pid))).await;
}
