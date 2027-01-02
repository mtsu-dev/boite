//! `boite` as the program that an agent or a script runs: its help, what it ends with, what it does with a request that
//! was sent twice, and the tools it gives over MCP.

use crate::core::{Core, Folder, write};
use api::{
    ThreadId,
    agent::env,
    questions::Asked,
    threads::Archive,
    turns::{Stop, StopParams},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

/// What a program started by an agent has around it.
struct Agent<'a> {
    folder: &'a Folder,
    has: Vec<(&'static str, String)>,
}

struct Ran {
    code: Option<i32>,
    output: String,
    errors: String,
}

impl<'a> Agent<'a> {
    /// That of a conversation, whose agent writes its token down for the test.
    async fn of(core: &mut Core, folder: &'a Folder, thread: ThreadId) -> Self {
        write(folder.path(), "project/tell", "printf %s \"$BOITE_AGENT_TOKEN\" > token");
        // The token is good for as long as the agent is at work.
        core.prompt(thread, "/run sh tell\n/ask go on?").await;
        core.hear::<Asked>(|asked| asked.0.thread_id == thread).await;
        let token = std::fs::read_to_string(folder.path().join("project/token")).unwrap();
        let has = vec![(env::URL, core.url.clone()), (env::TOKEN, token), (env::THREAD, thread.to_string())];
        Self { folder, has }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
        for name in [env::URL, env::TOKEN, env::THREAD] {
            command.env_remove(name);
        }
        command.envs(self.has.clone()).env("BOITE_DATA_DIR", self.folder.data()).current_dir(self.folder.path());
        command
    }

    fn run(&self, words: &[&str]) -> Ran {
        let ran = self.command().args(words).output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Ran { code: ran.status.code(), output: text(ran.stdout), errors: text(ran.stderr) }
    }

    fn json(&self, words: &[&str]) -> Value {
        let ran = self.run(&[words, &["--json"]].concat());
        serde_json::from_str(&ran.output).unwrap_or_else(|_| panic!("{words:?}: {}{}", ran.output, ran.errors))
    }
}

#[test]
fn a_call_that_is_not_right_is_told_how_to_be_without_a_core() {
    let folder = Folder::new();
    let person = Agent { folder: &folder, has: vec![] };
    for (words, told) in [
        (&["where", "--no-such"][..], "unknown flag --no-such\nusage: boite where\n"),
        (&["delegate", "result", "--limit", "20000"], "needs an integer from 1 to 16000\nusage: boite delegate result"),
        // The second round of a council has the members of the first, and what is said of others would be lost.
        (
            &["delegate", "council", "again", "c", "x", "--models", "a,b"],
            "delegate council: unknown flag --models; boite",
        ),
        (&["delegate", "council", "x", "--worktree"], "[--role <member>=<text>]... [--timeout <minutes per round>]; "),
        (&["delegate", "council", "x", "--loud"], "delegate council: unknown flag --loud; boite delegate council"),
        (&["delegate", "council", "table", "c", "--wait"], "delegate council: unknown flag --wait; boite"),
        (&["council", "x"], "unknown command council: it is boite delegate council <request>\n"),
        (&["version"], "unknown command version: it is boite --version\n"),
        (&["No_plugin", "x"], "must be lowercase words joined by hyphens\nusage: boite <command> [args] [--json]\n"),
        (&["thread", "show", "x", "--full"], "boite threads read <thread>"),
        (&["app", "nope"], "unknown app action nope\nusage: boite app"),
        // Only the first of them would be deleted, and the command would say that all is well.
        (&["thread", "remove", "a", "b"], "thread remove does not take \"b\"\nusage: boite thread "),
        (&["threads", "inbox", "extra"], "threads inbox does not take \"extra\"\nusage: boite threads inbox"),
    ] {
        let ran = person.run(words);
        assert_eq!((ran.code, &*ran.output), (Some(2), ""), "{words:?}: {}", ran.errors);
        assert!(ran.errors.contains(told), "{words:?}: {}", ran.errors);
    }

    // A script that forgot its command takes no page of help for an answer.
    let whole = person.run(&["help"]);
    assert_eq!((whole.code, &*whole.output), (Some(0), ""));
    assert!(whole.errors.contains("\n  where  "), "{}", whole.errors);
    for family in ["task", "delegate", "browser", "design", "workflow", "secret", "logs", "window"] {
        let told = person.run(&["help", family]).output;
        assert!(told.contains(&format!("boite {family}")) || told.contains(&format!("\n  {family}")), "{told}");
        assert_eq!(told, person.run(&[family, "--help"]).output);
        assert_eq!(person.json(&[family, "help"])["help"].as_str().map(str::trim_end), Some(told.trim_end()));
    }

    // Nothing says more of these, and an empty line would say less.
    for word in ["help", "echo"] {
        let told = person.run(&["help", word]);
        assert_eq!(told.code, Some(0));
        assert!(told.output.starts_with("usage: boite <command> [args] [--json]\n"), "{word}: {}", told.output);
        assert_eq!(person.json(&["help", word])["help"], json!(told.output.trim_end()));
    }

    // It was typed right, and nobody is there to answer it.
    let alone = person.run(&["projects"]);
    assert_eq!((alone.code, &*alone.output), (Some(1), ""));
    assert!(alone.errors.starts_with("error: no core has run on "), "{}", alone.errors);
    let nowhere = person.run(&["where"]);
    assert_eq!(nowhere.code, Some(1));
    assert!(nowhere.errors.contains("BOITE_THREAD_ID is not set"), "{}", nowhere.errors);
}

/// A core takes a connection that only stops for one that broke, and warns of it.
#[tokio::test]
async fn a_call_says_goodbye_and_the_owner_reads_the_state_without_a_conversation() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let way = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let has = vec![("BOITE_TOKEN", core.token.clone())];
    let url = format!("http://{}", way.local_addr().unwrap());
    let mut command = Agent { folder: &folder, has }.command();
    let ran = host::task::spawn_blocking(move || command.args(["state", "version", "--core", &url]).output().unwrap());
    let (from, _) = way.accept().await.unwrap();
    let to = TcpStream::connect(core.url.trim_start_matches("http://")).await.unwrap();
    let ((mut said, mut heard), (mut answers, mut asks)) = (from.into_split(), to.into_split());
    host::task::spawn(async move { tokio::io::copy(&mut answers, &mut heard).await });
    let (mut last, mut buffer) = (vec![], vec![0; 4096]);
    while let Ok(count @ 1..) = said.read(&mut buffer).await {
        last = buffer[..count].to_vec();
        asks.write_all(&last).await.unwrap();
    }
    let ran = ran.await.unwrap();
    let told = String::from_utf8(ran.stdout).unwrap();
    assert!(told.starts_with("version: "), "{told}{}", String::from_utf8_lossy(&ran.stderr));
    // The end of a WebSocket: two bytes, under a mask of four.
    assert_eq!(last[last.len().saturating_sub(8)..][..2], [0x88, 0x82], "{last:?}");
    core.stop().await;
}

#[test]
fn a_folder_of_another_machine_goes_as_it_was_typed_in_git_bash() {
    let folder = Folder::new();
    write(folder.path(), "Git/usr/bin/msys-2.0.dll", "");
    let git = folder.path().join("Git");
    let has = vec![("MSYSTEM", "MINGW64".into()), ("PATH", git.join("usr/bin").display().to_string())];
    let person = Agent { folder: &folder, has };
    // What the shell makes of `/home/ada`.
    let given = format!("{}/home/ada", git.display()).replace('\\', "/");
    for (words, received) in [
        (&[&*given, "--core", "http://127.0.0.1:9"][..], "/home/ada"),
        (&[&*given, "--machine", "desk"], "/home/ada"),
        (&[&*given], &*given),
    ] {
        let told = person.run(words).errors;
        assert!(told.starts_with(&format!("unknown command {received}: ")), "{words:?}: {told}");
    }
}

#[tokio::test]
async fn a_request_that_is_sent_again_is_done_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::of(&mut core, &folder, thread).await;
    let project = agent.json(&["where"])["projectId"].clone();
    let new = ["thread", "new", project.as_str().unwrap(), "/say Done.", "--request-id", "the-same-one"];
    let first = agent.json(&new);
    assert_eq!(agent.json(&new)["thread"]["id"], first["thread"]["id"]);

    let refused = agent.run(&["thread", "send", "thr_nobody", "hello"]);
    assert_eq!((refused.code, &*refused.output), (Some(1), ""), "{}", refused.errors);
    let another = agent.run(&["threads", "--thread", first["thread"]["id"].as_str().unwrap()]);
    assert!(another.code == Some(1) && another.errors.contains("this"), "{}", another.errors);

    // What it leaves running still speaks for the conversation, until that is put away.
    core.call::<Stop>(StopParams { thread_id: thread, expected_turn_id: None }).await;
    assert_eq!(agent.json(&["where"])["threadId"], json!(thread));
    core.ask::<Archive>(json!({ "threadId": thread, "archived": true, "stopRunning": true })).await;
    assert_eq!(agent.run(&["where"]).code, Some(1));
    core.stop().await;
}

/// Each says what is wrong with it, then how it is written: a script tells that from a failure by its code.
#[tokio::test]
async fn a_call_with_a_wrong_option_is_a_usage_error() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::of(&mut core, &folder, thread).await;
    for (typed, told) in [
        ("delegate council x --timeout abc", "--timeout needs a whole number from 1 to 120, got abc"),
        ("logs --min-level loud", "--min-level expects debug, info, warn or error"),
        ("logs --origin moon", "--origin expects core, shell or ui"),
        ("logs problems --since x", "--since expects 30m, 2h, 1d or a date, got x"),
        (
            "logs --turn t",
            "--level, --turn and --anonymize are the owner's; an agent uses --min-level, --since, --search and --mine",
        ),
        ("transcripts read thr_x --after x", "--after needs a whole number"),
        ("issue draft --description D", "issue needs --title"),
        ("issue draft --title T", "issue needs --description or --description-file"),
        ("secret write nothere", "boite secret write needs --env-file <path> and --key <VAR>"),
        ("window list extra", "window list does not take \"extra\""),
        ("window watch", "window needs exactly one of --id, --process or --title"),
        ("window screenshot --title a --id b", "window needs exactly one of --id, --process or --title"),
        ("window screenshot --title a --max abc", "window --max needs a whole number"),
        (
            "window screenshot --title a --crop 1,2",
            "window --crop takes x,y,w,h in pixels, or in fractions from 0 to 1",
        ),
        ("window clip --title a", "window clip needs --seconds (at most 10)"),
        ("window clip --title a --seconds x", "window --seconds needs a number"),
        ("desktop start --size", "desktop start --size takes WIDTHxHEIGHT, such as 1280x800"),
        ("desktop start --size big", "desktop start --size takes WIDTHxHEIGHT, such as 1280x800"),
        ("desktop run", "desktop run needs a program, such as: boite desktop run gnome-calculator"),
        ("desktop stop extra", "desktop stop does not take extra"),
    ] {
        let ran = agent.run(&typed.split(' ').collect::<Vec<_>>());
        assert_eq!((ran.code, &*ran.output), (Some(2), ""), "{typed}: {}", ran.errors);
        assert!(ran.errors.starts_with(&format!("{told}\nusage: boite ")), "{typed}: {}", ran.errors);
    }
    let doctor = agent.run(&["doctor"]);
    assert_eq!((doctor.code, &*doctor.errors), (Some(1), "error: boite doctor is the owner's; ask the user\n"));
    core.stop().await;
}

/// Whoever reads the error types the command again from it, and has nothing else to go by.
#[tokio::test]
async fn an_agent_that_is_refused_reads_what_to_do() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let near = core.thread(&folder).await.id.to_string();
    let agent = Agent::of(&mut core, &folder, thread).await;
    let (own, there) =
        (agent.json(&["threads", "inbox"])["self"]["coreId"].as_str().unwrap().to_string(), "f".repeat(64));
    // Longer than what the core says of an error, and Windows takes 32,767 letters for a whole command.
    let (huge, lines) = ("z".repeat(20_000), "a/b said \"no\"\n".repeat(1400));
    write(folder.path(), "project/a.txt", "one\ntwo\n");

    let mut wrong = vec![];
    let mut check = |words: &[&str], code, told: &str| {
        let ran = agent.run(words);
        if (ran.code, &*ran.output) != (Some(code), "") || !ran.errors.contains(told) || ran.errors.len() > 1000 {
            let short = |text: &str| text.chars().take(300).collect::<String>();
            let (typed, said) = (short(&words.join(" ")), short(&format!("{}{}", ran.output, ran.errors)));
            wrong.push(format!("{typed}: {:?}, {} bytes: {said}", ran.code, ran.errors.len()));
        }
    };
    let lost = "error: target: no reachable thread has this address\n";
    let moment = r#"{"tokens":200000,"moments":["cache-expiry"]}"#;
    let (here, far) = (format!("{own}/thr_nobody"), format!("{there}/thr_nobody"));
    let (named, long) = (format!("@{huge}"), format!("{huge} {}", "z".repeat(8000)));
    for (words, told) in [
        (&["mochi", "notice", "x"][..], "is not a mochi's: only a mochi does this, or the user in Boite\n"),
        (&["threads", "log", "@thr_nobody"], lost),
        (&["threads", "log", &here], lost),
        (&["threads", "log", &far], "error: "),
        (&["threads", "wait", "@thr_nobody", "--timeout", "0"], lost),
        (&["threads", "wait", &far, "--timeout", "0"], "error: "),
        (&["task", "start", &huge], "error: no task zzz"),
        (&["task", "start", &long], "error: no task zzz"),
        (&["show", "project/a.txt:abc"], "project/a.txt:abc names no line of project/a.txt: expected <file>:<line>"),
        (&["show", "project/a.txt:+1"], "project/a.txt:+1 names no line of project/a.txt"),
        (&["show", "project/a.txt:99999999999"], "project/a.txt:99999999999 names no line of project/a.txt"),
        (&["show", "project/a.txt:1:2"], "project/a.txt:1:2 names no line of project/a.txt"),
        (&["show", "project/b.txt:abc"], "does not exist"),
        (&["thread", "move", "zzz"], "error: no project zzz in Boite; boite projects lists them\n"),
        (&["settings", "request", "autoCompact", "true", "--why", "x"], moment),
        (&["settings", "request", "autoCompact", "{}", "--why", "x"], moment),
        (&["settings", "request", "cacheKeepalive", "3", "--why", "x"], r#"{"hours":1}"#),
    ] {
        check(words, 1, told);
    }

    let an_address = "needs a thread from boite threads\nusage: boite threads send <thread> <text>";
    let to = "send needs an address: a thread id, <machine>/<thread-id>, a subagent, your parent or a message id\n";
    let reply =
        "threads reply needs an incoming message id from threads inbox\nusage: boite threads reply <message-id>";
    for (words, told) in [
        (&["threads", "send", &near][..], "needs message text\nusage: boite threads send <thread> <text>"),
        (&["threads", "reply", "nothing", "x"], reply),
        (&["threads", "reply"], "usage: boite threads reply <message-id> <text>"),
        (&["delegate", "send"], "usage: boite delegate send <thread-id> <text>\n"),
        (&["threads", "send", " ", "x"], an_address),
        (
            &["threads", "send", "@", "x"],
            "thread: expected <thread-id>, <machine>/<thread-id> or <core-id>/<thread-id>",
        ),
        (&["threads", "read", " "], "usage: boite threads read <thread>"),
        (&["threads", "read", "@"], "thread: expected <thread-id>, <machine>/<thread-id> or <core-id>/<thread-id>"),
        (&["threads", "wait", " ", "--timeout", "0"], "thread: expected <thread-id>"),
        (&["threads", "log", &near, &lines], "does not take \"a/b said \\\"no\\\"\\n"),
        (&["threads", "send", &lines, &near], "thread: expected <thread-id>"),
        (&["threads", "read", &named], "thread: expected <thread-id>"),
        (&["send", " ", "x"], to),
        (&["send", "@", "x"], to),
        (&["threads", "read", &near, "--last", "0"], "--last needs an integer from 1 to 100\nusage: "),
        (&["threads", "read", &near, "--last", "101"], "--last needs an integer from 1 to 100\nusage: "),
        // None of it has left: what was exchanged with that one is looked at below.
        (&["threads", "send", &near, "x", "--wait", "--timeout", "999"], "--timeout: expected 0 to 300 seconds\n"),
        (&["threads", "ask", "x", "--wait", "--timeout", "999"], "--timeout: expected 0 to 300 seconds\n"),
        (&["delegate", "wait", "--timeout", "3600.1"], "--timeout: expected 0 to 3600 seconds\nusage: "),
        (&["logs", "--limit", "501"], "--limit needs an integer from 1 to 500\nusage: boite logs"),
        (&["secret", "ask", "A_KEY", "--why", "x", "--timeout", "61"], "--timeout takes 1 to 60 whole minutes\n"),
    ] {
        check(words, 2, told);
    }
    let builds = agent.run(&["builds", "--json"]);
    if builds.code != Some(0) || !builds.output.contains("\"machines\":[") {
        wrong.push(format!("builds: {:?}: {}", builds.code, builds.errors));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // What is right goes on.
    let quiet = format!("no message exchanged with @{near} yet\n");
    assert_eq!(agent.run(&["threads", "log", &format!("@{near}")]).output, quiet);
    assert_eq!(agent.run(&["threads", "wait", &format!("@{near}"), "--timeout", "0"]).code, Some(0));
    assert_eq!(agent.run(&["threads", "wait", "--timeout", "0"]).code, Some(0));
    assert_eq!(agent.run(&["show", "project/a.txt:2"]).code, Some(0));
    core.stop().await;
}

/// `boite mcp` at work, as the program of an agent starts it.
struct Tools {
    process: Child,
    says: BufReader<ChildStdout>,
    hears: Option<ChildStdin>,
}

impl Tools {
    fn of(agent: &Agent) -> Self {
        let mut command = agent.command();
        command.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut process = command.spawn().unwrap();
        let (says, hears) = (BufReader::new(process.stdout.take().unwrap()), process.stdin.take());
        Self { process, says, hears }
    }

    fn tell(&mut self, message: &Value) {
        writeln!(self.hears.as_mut().unwrap(), "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.tell(&json!({ "jsonrpc": "2.0", "id": method, "method": method, "params": params }));
        self.next(method)
    }

    fn next(&mut self, id: &str) -> Value {
        let mut line = String::new();
        self.says.read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!((&answer["jsonrpc"], &answer["id"]), (&json!("2.0"), &json!(id)), "{answer}");
        answer
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.ask("tools/call", json!({ "name": name, "arguments": arguments }))
    }

    /// What it ends with once nobody speaks to it any more, and what went wrong.
    fn end(mut self) -> (Option<i32>, String) {
        self.hears = None;
        let ended = self.process.wait_with_output().unwrap();
        (ended.status.code(), String::from_utf8(ended.stderr).unwrap())
    }
}

#[tokio::test]
async fn an_agent_has_the_commands_as_tools() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let agent = Agent::of(&mut core, &folder, thread).await;
    let mut tools = Tools::of(&agent);
    let begun = tools.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} }));
    assert_eq!(begun["result"]["protocolVersion"], "2025-06-18");
    tools.tell(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let listed = tools.ask("tools/list", json!({}))["result"].take();
    // Each session of an agent reads it whole.
    assert!(listed.to_string().len() < 14_000, "{}", listed.to_string().len());
    let is_whole = |tool: &Value| tool["inputSchema"]["additionalProperties"] == false && tool["description"] != "";
    assert!(listed["tools"].as_array().unwrap().iter().all(is_whole));

    let mut result = |name, given| tools.call(name, given)["result"]["structuredContent"]["result"].take();
    assert_eq!(result("boite_where", json!({}))["threadId"], json!(thread));
    assert_eq!(result("boite_projects", json!({ "limit": 1 }))["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(result("boite_thread_model", json!({}))["when"], "current");
    for (name, given, why) in [
        ("boite_where", json!({ "threadId": "other" }), "threadId"),
        ("boite_plan_set", json!({}), "tasks"),
        ("boite_delegate_result", json!({ "agentId": "x", "turnId": "y" }), ""),
    ] {
        let refused = tools.call(name, given)["result"].take();
        assert!(refused["isError"] == true && refused.to_string().contains(why), "{name}: {refused}");
    }
    assert_eq!(tools.call("run_command", json!({ "command": "pwd" }))["error"]["code"], -32602);

    // A long plan is one message. One that is too long is refused, and the session goes on.
    let tasks: Vec<_> =
        (0..100).map(|n| json!({ "id": n.to_string(), "text": "é".repeat(1000), "status": "pending" })).collect();
    let set = tools.call("boite_plan_set", json!({ "tasks": tasks }));
    assert!(set["result"].is_object() && set["result"]["isError"].is_null(), "{set}");
    tools.tell(&json!("x".repeat(3 << 20)));
    let mut told = String::new();
    tools.says.read_line(&mut told).unwrap();
    assert!(told.contains("-32600") && told.contains("larger than"), "{told}");
    assert_eq!(tools.ask("ping", json!({}))["result"], json!({}));

    // A call that is taken back is not answered, and what it waits for goes on.
    let child = json!({ "task": "/hear", "requestId": "to-be-heard" });
    let child = tools.call("boite_delegate_spawn", child)["result"]["structuredContent"]["result"].take();
    let wait = json!({ "name": "boite_delegate_wait", "arguments": {} });
    tools.tell(&json!({ "jsonrpc": "2.0", "id": "wait", "method": "tools/call", "params": wait }));
    tools.tell(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "wait" } }));
    let stopped = tools.call("boite_delegate_stop", json!({}));
    assert!(stopped["result"]["isError"].is_null() && !child["thread"].is_null(), "{child} {stopped}");
    assert_eq!(tools.end(), (Some(0), String::new()));

    // A script asks and stops speaking at once: it has its answer all the same.
    let mut script = Tools::of(&agent);
    script
        .tell(&json!({ "jsonrpc": "2.0", "id": "last", "method": "tools/call", "params": { "name": "boite_where" } }));
    script.hears = None;
    assert_eq!(script.next("last")["result"]["structuredContent"]["result"]["threadId"], json!(thread));
    assert_eq!(script.end(), (Some(0), String::new()));

    // The owner has the app, and is not taken for an agent.
    for token in [String::new(), core.token.clone()] {
        let mut owner = Agent { folder: &folder, has: agent.has.clone() };
        owner.has[1].1 = token;
        let (code, told) = Tools::of(&owner).end();
        assert!(code == Some(1) && told.contains("thread-bound") && !told.contains(&core.token), "{told}");
    }
    core.stop().await;
}
