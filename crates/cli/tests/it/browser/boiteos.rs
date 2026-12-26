//! The servers of an agent on BoiteOS, which run in a network of its own: its browser reaches them through a proxy of
//! the machine. The pages of this test stand in for that proxy, on its port.

use super::{Typed, pages, panel::Panel, start};
use crate::core::{Core, Folder, write};
use api::{ThreadId, agent::env, artifacts, browser, questions, threads};
use serde_json::json;
use std::{net::TcpListener, process::Command};

const NAMES: [(&str, &str); 2] = [("BOITEOS_THREAD", "Fix_Login"), ("BOITEOS_PROJECT", "shop")];

/// The agent of a conversation, as its programs speak to the core.
struct Agent<'a> {
    typed: Typed<'a>,
    url: String,
    token: String,
}

impl<'a> Agent<'a> {
    /// Its token is good while its turn goes on.
    async fn of(core: &mut Core, folder: &'a Folder) -> Self {
        let thread = core.thread(folder).await.id;
        write(folder.path(), "project/tell", "printf %s \"$BOITE_AGENT_TOKEN\" > token");
        core.prompt(thread, "/run sh tell\n/ask go on?").await;
        core.hear::<questions::Asked>(|asked| asked.0.thread_id == thread).await;
        let token = std::fs::read_to_string(folder.path().join("project/token")).unwrap();
        Self { typed: Typed { folder, thread }, url: core.url.clone(), token }
    }

    fn runs(&self, words: &[&str], names: &[(&str, &str)]) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
        for (name, _) in NAMES {
            command.env_remove(name);
        }
        let own = [(env::URL, &self.url), (env::TOKEN, &self.token), (env::THREAD, &self.typed.thread.to_string())];
        command.args(words).envs(own).envs(names.iter().copied());
        command.env("BOITE_DATA_DIR", self.typed.folder.data()).current_dir(self.typed.folder.path());
        let ran = command.output().unwrap();
        assert!(ran.status.success(), "{words:?}: {}", String::from_utf8_lossy(&ran.stderr));
    }

    /// The address of the page it is on.
    async fn is_at(&self) -> String {
        self.typed.say(&["get", "url"]).await
    }

    /// Where a command leaves it.
    async fn goes(&self, words: &[&str], names: &[(&str, &str)]) -> String {
        self.runs(words, names);
        self.is_at().await
    }
}

/// A person types an address in the browser of a conversation.
async fn types(core: &Core, thread: ThreadId, url: &str) -> String {
    let action = json!({ "kind": "open", "url": url, "manual": true });
    let opened = core.ask::<browser::Command>(json!({ "threadId": thread, "action": action })).await;
    opened.url.unwrap()
}

#[tokio::test]
async fn a_server_of_an_agent_on_boiteos_is_reached_in_its_own_network() {
    let Ok(proxy) = TcpListener::bind("127.0.0.1:8070") else {
        println!("skipped: something else is on the port of the proxy");
        return;
    };
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    pages::serve_at(proxy);
    let site = pages::serve();
    let port = site.rsplit(':').next().unwrap();
    let asked = format!("http://localhost:{port}/second?a=1#b");
    let there = format!("http://{port}.fix_login.shop.localhost:8070/second?a=1#b");
    write(folder.path(), "open.js", format!("await page.goto({asked:?});"));

    let commands: [&[&str]; 5] = [
        &["browse", &asked],
        &["browser", "open", &asked],
        &["browser", "tab", "new", &asked],
        &["browser", "run", "open.js"],
        &["browser", "navigate", &asked],
    ];
    let plain = Agent::of(&mut core, &folder).await;
    for command in commands {
        assert_eq!(plain.goes(command, &[]).await, asked, "{command:?}");
        assert_eq!(plain.goes(command, &NAMES[..1]).await, asked, "{command:?}");
    }
    // Each in a conversation that knows nothing yet, so each has to say the names itself.
    let mut agents = vec![];
    for command in commands {
        let agent = Agent::of(&mut core, &folder).await;
        // These two go on in the tab there is.
        if ["run", "navigate"].contains(&command[1]) {
            agent.runs(&["browser", "open", &format!("{site}/form")], &[]);
        }
        assert_eq!(agent.goes(command, &NAMES).await, there, "{command:?}");
        agents.push(agent);
    }
    // What the panel shows may be no page.
    let agent = Agent::of(&mut core, &folder).await;
    agent.runs(&["open", "trace"], &NAMES);
    assert_eq!(types(&core, agent.typed.thread, &asked).await, there);

    let agent = agents.pop().unwrap();
    let thread = agent.typed.thread;

    // What the user opens there follows the agent, and in no other conversation.
    assert_eq!(types(&core, thread, &asked).await, there);
    let owner = json!({ "thread": "fix_login", "project": "shop" });
    let status = json!({ "threadId": plain.typed.thread, "action": { "kind": "status" }, "boiteos": owner });
    core.ask::<browser::Command>(status).await;
    assert_eq!(types(&core, plain.typed.thread, &asked).await, asked);
    // In a conversation of its own: an agent waits while a person acts in its tab.
    let mut panel = Panel::open(&core, agents[1].typed.thread, 640).await;
    panel.input(json!({ "kind": "navigate", "url": format!("http://127.0.0.1:{port}/form") })).await;
    panel.until(|page| page.url == format!("http://{port}.fix_login.shop.localhost:8070/form")).await;
    drop(panel);

    // A call without the names keeps them, and a wait looks for the address that the tab shows.
    agent.runs(&["browser", "status"], &[]);
    assert_eq!(agent.goes(&["browser", "open", &asked], &[]).await, there);
    let second = format!("http://localhost:{port}/second**");
    agent.runs(&["browser", "wait", "--url", &second, "--timeout", "3000"], &[]);
    agent.runs(&["browser", "wait", "--url", "**/second**", "--timeout", "3000"], &[]);

    // The page of a question is the one the agent has open.
    let tabs = json!({ "threadId": thread });
    let before = core.ask::<browser::Status>(tabs.clone()).await.tabs.len();
    agent.runs(&["ask", "Does it look right?", "Yes", "No", "--open", &asked], &[]);
    let is_it = |asked: &questions::Asked| asked.0.thread_id == thread && asked.0.open.is_some();
    let question = core.hear::<questions::Asked>(is_it).await.0;
    core.ask::<questions::OpenPage>(json!({ "threadId": thread, "questionId": question.id })).await;
    assert_eq!(agent.is_at().await, there);
    assert_eq!(core.ask::<browser::Status>(tabs).await.tabs.len(), before);

    // What the core serves itself is on this machine.
    let own = format!("{}/", core.url);
    assert_eq!(agent.goes(&["browser", "open", &own], &NAMES).await, own);
    write(folder.path(), "project/page.html", "<title>Page</title>");
    let preview = json!({ "threadId": thread, "path": "page.html" });
    let preview = core.ask::<artifacts::Preview>(preview).await.url;
    assert_eq!(agent.goes(&["browser", "open", &preview], &NAMES).await, preview);

    // A name that is none takes the ones before it away.
    let wrong = [NAMES[0], ("BOITEOS_PROJECT", "shop.example.com/")];
    assert_eq!(agent.goes(&["browser", "open", &asked], &wrong).await, asked);
    assert_eq!(agent.goes(&["browser", "open", &asked], &[]).await, asked);

    // Put away, a conversation forgets where its agent ran.
    let thread = agents[0].typed.thread;
    assert_eq!(types(&core, thread, &asked).await, there);
    for archived in [true, false] {
        core.ask::<threads::Archive>(json!({ "threadId": thread, "archived": archived })).await;
    }
    assert_eq!(types(&core, thread, &asked).await, asked);
    core.stop().await;
}
