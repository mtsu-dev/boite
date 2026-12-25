//! A plugin in the folder of its author: what it adds, and what its programs may ask of the core.

use super::*;
use crate::{
    commands::boite,
    core::{commands, holds, sh, soon},
    devices::Phone,
    group::{join, through},
    workflows::when,
};
use api::{
    Time,
    brain::Commands,
    code,
    devices::Focus,
    plugins::{Accounts, ChangeAccount, Dev, GetSettings, List, Run, SetEnabled, SetGrants, SetSettings, Uninstall},
    threads, todos, turns,
    workflows::{self, StepStatus},
};

fn greeter(more: &Value) -> Value {
    let mut all = json!({
        "runtime": "bun", "executable": "hello", "permissions": ["threads.read"],
        "provides": {
            "commands": command("hello-threads"),
            "skills": [{ "name": "hello-guide", "description": "How to greet.", "body": "# Greet\n\nSay hello." }],
            "prompt": "Greet the user once.",
            "slashCommands": [{ "name": "hello-review", "description": "Review", "prompt": "Say hello, then review" }],
        },
    });
    for (name, value) in more.as_object().unwrap() {
        all[name] = value.clone();
    }
    all
}

#[tokio::test]
async fn a_plugin_adds_a_command_a_skill_a_prompt_and_a_slash_command() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let place = written(&folder, "hello", greeter(&json!({})));
    let said = boite(&folder, &["plugin", "dev", "written/hello"]).unwrap();
    let expected = [
        &*format!("hello 1.0.0 runs from {}", host::real(&place).unwrap().display()),
        "commands: boite hello-threads",
        "skills: hello-guide",
        "slash commands: /hello-review",
        "prompt: added to every new agent session's guide",
        "permissions: threads.read",
    ];
    assert_eq!(said.lines().collect::<Vec<_>>(), expected);

    // Its words reach it as they are, and it answers as it wants.
    let failed = boite(&folder, &["hello-threads", "--fail", "--json", "two words", "--", "-v"]).unwrap_err();
    assert_eq!(failed, "to stderr");
    let said = boite(&folder, &["hello-threads", "--json"]).unwrap();
    let data = folder.data().join("plugin-data").join("hello");
    let place_of_caller = sh(&host::real(folder.path()).unwrap());
    let told = [
        "args hello-threads --json\n",
        &format!("in {place_of_caller} for nobody\n"),
        &format!("hello keeps {}\n", data.display()),
        "agent none\n",
    ];
    holds(&said, &told);
    assert!(data.is_dir() && token(&said) != core.token, "{said}");
    let unknown = boite(&folder, &["nope-cmd"]).unwrap_err();
    // What follows its reason comes with the code of a command that was typed wrong.
    let told = ["boite nope-cmd is no boite command", "plugin commands: hello-threads\nusage: boite <command>"];
    holds(&unknown, &told);
    assert!(boite(&folder, &["council"]).unwrap_err().contains("it is boite delegate council <request>"));

    // An agent is told, and runs it in its own folder and as its own conversation.
    let thread = core.thread(&folder).await;
    core.keep_agents().await;
    core.answer(thread.id, "hello").await;
    let sql = "SELECT data ->> '$.session.instructions' FROM runs WHERE id = ?1";
    let guide: String = folder.journal().query_row(sql, [thread.id.to_string()], |row| row.get(0)).unwrap();
    let skill = ["plugins", "hello", "skills", "hello-guide", "SKILL.md"].into_iter().collect::<PathBuf>();
    let skill = folder.data().join(skill);
    let lines =
        ["`boite hello-threads [--json]`: Lists recent threads.", "From the HELLO plugin: Greet the user once."];
    holds(&guide, &[lines[0], lines[1], &format!("File: {}", skill.display())]);
    assert!(fs::read_to_string(skill).unwrap().contains("Say hello."));
    let said = core.answer(thread.id, &commands(["hello-threads again"])).await;
    let its_own = sh(&host::real(&thread.cwd).unwrap());
    holds(&said, &["args hello-threads again", &format!("in {its_own} for {}", thread.id), "agent none"]);

    // What a person types.
    let menu = json!(core.call::<Commands>(Empty {}).await);
    let listed = json!({ "name": "hello-review", "description": "Review", "hint": null });
    assert!(menu.as_array().unwrap().contains(&listed), "{menu}");
    assert_eq!(core.answer(thread.id, "/hello-review the diff").await.trim(), "Say hello, then review the diff");

    // An edit counts at once, and nothing of the folder goes when the plugin does.
    write(&place, "hello.js", "echo edited");
    assert_eq!(boite(&folder, &["hello-threads"]).unwrap(), "edited");
    core.ask::<SetEnabled>(json!({ "id": "hello", "enabled": false })).await;
    let off = boite(&folder, &["hello-threads"]).unwrap_err();
    assert!(off.contains("no installed plugin provides it"), "{off}");
    let removed = boite(&folder, &["plugin", "dev", "--remove", "hello"]).unwrap();
    assert_eq!(removed, "removed hello; its folder and data stay");
    assert!(place.join("hello.js").exists() && data.is_dir());
    assert_eq!(row(&core, "hello").await, None);
    core.stop().await;
}

#[tokio::test]
async fn a_plugin_reaches_what_it_was_granted_until_it_was_not() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let place = written(&folder, "hello", greeter(&json!({ "permissions": ["threads.read", "todos"] })));
    let all = json!({ "threadId": core.thread(&folder).await.id });
    let load = async || core.ask::<Dev>(json!({ "path": place })).await;
    assert_eq!(json!(load().await.permissions), json!(["threads.read", "todos.read", "todos.write"]));
    let run = async || {
        let cwd = folder.path();
        let asked = json!({ "name": "hello-threads", "args": [], "cwd": cwd });
        core.attempt::<Run>(asked).await.map(|ran| token(&ran.stdout)).map_err(|problem| problem.message)
    };
    let first = run().await.unwrap();
    let (plugin, _events) = as_plugin(&core, &first).await.unwrap();
    plugin.call::<threads::List>(&threads::ListParams::default()).await.unwrap();
    let closed = plugin.call::<List>(&Empty {}).await.unwrap_err();
    let whose = "installing, removing, granting, turning off and setting up plugins is the owner's";
    // Its token is as good as before.
    let refusal = (code::REFUSED, format!("plugins.list is never open to plugins: {whose}"));
    assert_eq!((closed.code, closed.message), refusal);

    // Less is granted: the program that already talks is cut off, and so is its key.
    core.ask::<SetGrants>(json!({ "id": "hello", "grants": ["threads.read"] })).await;
    soon("the socket closes", async || plugin.call::<threads::List>(&threads::ListParams::default()).await.is_err())
        .await;
    as_plugin(&core, &first).await.err().expect("its key opens nothing");
    let second = run().await.unwrap();
    let (plugin, _events) = as_plugin(&core, &second).await.unwrap();
    let list = serde_json::from_value(all).unwrap();
    let refused = plugin.call::<todos::List>(&list).await.unwrap_err();
    assert_eq!(
        refused.message,
        "todos.list needs the plugin permission todos.read, which the owner did not grant (granted: threads.read)"
    );
    // Its owner loads it again, with all that it asks for.
    load().await;
    let third = run().await.unwrap();
    assert_ne!(third, second);
    load().await;
    assert_eq!(run().await.unwrap(), third, "nothing changed: nor does its key");

    // Whoever can write the folder gives it nothing.
    let mut wider =
        manifest("hello", greeter(&json!({ "permissions": ["threads.read", "todos.write", "projects.read"] })));
    write(&place, "boite-plugin.json", wider.to_string());
    run().await.unwrap_err();
    let state = row(&core, "hello").await.unwrap();
    assert_eq!(state["status"], "error");
    let expected = "changed its permissions from [threads.read, todos.read, todos.write] to [projects.read, threads.read, todos.write] since boite plugin dev loaded it";
    assert!(state["error"].as_str().unwrap().contains(expected), "{state}");
    load().await;
    run().await.unwrap();

    // Two cannot bring one name.
    wider["id"] = json!("other");
    wider["executable"] = json!("other");
    wider["provides"] = json!({ "commands": command("hello-threads") });
    let other = written(&folder, "other", wider);
    let taken = core.refused::<Dev>(json!({ "path": other })).await.message;
    assert!(taken.contains("hello-threads") && taken.contains("hello"), "{taken}");
    core.ask::<Uninstall>(json!({ "id": "hello" })).await;
    core.ask::<Dev>(json!({ "path": other })).await;
    core.stop().await;
}

/// What its permissions open is no more than a paired device has of it.
#[tokio::test]
async fn a_plugin_gets_no_more_than_a_device() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let more = json!({ "permissions": ["files.read", "projects.write", "screens.read"] });
    core.ask::<Dev>(json!({ "path": written(&folder, "hello", greeter(&more)) })).await;
    let thread = core.thread(&folder).await.id;
    let asked = json!({ "name": "hello-threads", "args": [], "cwd": folder.path() });
    let key = token(&core.ask::<Run>(asked).await.stdout);
    let (plugin, _events) = as_plugin(&core, &key).await.unwrap();
    let project = folder.path().join("project");
    write(&project, "notes.txt", "hello");
    write(&project, ".env", "KEY=1");
    let file = |path: &str| json!({ "threadId": thread, "path": path });
    plugin.raw("files.read", &file("notes.txt")).await.unwrap();
    for (method, asked, why) in [
        ("files.read", file(".env"), "a paired device does not read credential files"),
        ("projects.add", json!({ "path": folder.data() }), "a paired device does not add boite's data folder"),
        ("devices.sessions", json!({ "threadId": thread }), "subscribe to the conversation before"),
    ] {
        let refused = plugin.raw(method, &asked).await.expect_err(method).message;
        assert!(refused.starts_with(why), "{refused}");
    }
    core.stop().await;
}

#[tokio::test]
async fn a_plugin_has_no_way_to_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    let (mut near, mut far) = (start(&folders[0]).await, Core::start(&folders[1]).await);
    let (_, far_id) = join(&mut near, &mut far).await;
    near.ask::<Dev>(json!({ "path": written(&folders[0], "hello", greeter(&json!({}))) })).await;
    let asked = json!({ "name": "hello-threads", "args": [], "cwd": folders[0].path() });
    let key = token(&near.ask::<Run>(asked).await.stdout);
    let hello = Phone::new().proof(&far_id, Time::now());
    let (answer, _) = through(&near, &far_id, &hello, json!(key)).await;
    let why = answer["error"]["message"].as_str().unwrap();
    assert!(why.starts_with("This machine passes on nothing"), "{answer}");
}

#[tokio::test]
async fn a_plugin_reads_the_settings_it_declares() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let settings = json!([
        { "key": "loud", "type": "switch", "label": "Loud", "default": false },
        { "key": "times", "type": "number", "label": "Times", "default": 2, "min": 1, "max": 5 },
    ]);
    let provides = json!({ "commands": command("hello-threads") });
    let place =
        written(&folder, "hello", greeter(&json!({ "permissions": [], "provides": provides, "settings": settings })));
    core.ask::<Dev>(json!({ "path": place })).await;
    let own = json!({ "id": "hello" });
    assert_eq!(json!(core.ask::<GetSettings>(own.clone()).await), json!({ "loud": false, "times": 2 }));

    let asked = json!({ "name": "hello-threads", "args": [], "cwd": folder.path() });
    let key = token(&core.ask::<Run>(asked).await.stdout);
    let (plugin, mut events) = as_plugin(&core, &key).await.unwrap();
    for wrong in [json!({ "times": 9 }), json!({ "none": 1 }), json!({ "loud": "yes" })] {
        core.refused::<SetSettings>(json!({ "id": "hello", "values": wrong })).await;
    }
    core.ask::<SetSettings>(json!({ "id": "hello", "values": { "times": 3 } })).await;
    let told = loop {
        let told = events.next().await.expect("the plugin hears of it");
        if told.is::<plugins::SettingsChanged>() {
            break told.text().to_string();
        }
    };
    assert!(told.contains("\"times\":3"), "{told}");
    let get = |id: &str| serde_json::from_value(json!({ "id": id })).unwrap();
    assert_eq!(json!(plugin.call::<GetSettings>(&get("hello")).await.unwrap())["times"], 3);
    assert_eq!(plugin.call::<GetSettings>(&get("other")).await.unwrap_err().code, code::REFUSED);
    core.stop().await;
}

#[tokio::test]
async fn what_a_plugin_does_bears_its_name() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let place = written(&folder, "hello", greeter(&json!({ "permissions": ["threads.write", "todos.write"] })));
    core.ask::<Dev>(json!({ "path": place })).await;
    let model = core.thread(&folder).await;
    let asked = json!({ "name": "hello-threads", "args": [], "cwd": folder.path() });
    let key = token(&core.ask::<Run>(asked).await.stdout);
    let (plugin, _events) = as_plugin(&core, &key).await.unwrap();
    let by = json!({ "pluginId": "hello", "pluginName": "HELLO" });

    let made = json!({ "projectId": model.project_id, "providerId": model.provider_id, "accountId": model.account_id });
    let made = plugin.call::<threads::Create>(&serde_json::from_value(made).unwrap()).await.unwrap();
    let made = json!(made);
    assert_eq!(made["createdBy"], by, "{made}");
    let id = made["id"].as_str().unwrap().parse().unwrap();
    let asked = json!({ "threadId": id, "prompt": "/slow 400\nhello" });
    let turn = plugin.call::<turns::Start>(&serde_json::from_value(asked).unwrap()).await.unwrap();
    let archive = serde_json::from_value(json!({ "threadId": id })).unwrap();
    plugin.call::<threads::Archive>(&archive).await.unwrap_err();
    core.finished(turn.id).await;
    let said = json!(core.messages(id).await[0]);
    assert_eq!(said["parts"][0]["byPlugin"], by, "{said}");

    let card = serde_json::from_value(json!({ "threadId": id, "text": "Water the plants" })).unwrap();
    assert_eq!(json!(plugin.call::<todos::Add>(&card).await.unwrap())["plugin"], by);
    core.ask::<Focus>(json!({ "threadId": null, "protectedThreadIds": [model.id] })).await;
    let asked = serde_json::from_value(json!({ "threadId": model.id })).unwrap();
    let why = plugin.call::<threads::Archive>(&asked).await.unwrap_err().message;
    assert_eq!(why, "threadId: unsent input is still open on a device; expected an idle conversation family");
    // What a person paused would end with it, and they are not asked.
    core.subscribe(id).await;
    let steps = json!([{ "id": "look", "task": "all is in place", "checkpoint": true }]);
    let run = json!({ "threadId": id, "requestId": "one", "plan": { "name": "Look", "steps": steps } });
    let run = core.ask::<workflows::Start>(run).await;
    when(&mut core, &run, |run| run.nodes[0].status == StepStatus::Done).await;
    let control = |action: &str| json!({ "threadId": id, "runId": run.id, "action": action });
    core.ask::<workflows::Control>(control("pause")).await;
    let why = plugin.call::<threads::Archive>(&archive).await.unwrap_err().message;
    assert_eq!(why, "threadId: a workflow is still running; expected an idle conversation family");
    core.ask::<workflows::Control>(control("stop")).await;
    let row = json!(plugin.call::<threads::Archive>(&archive).await.unwrap());
    assert_eq!((&row["archived"], &row["archiveReason"]["type"]), (&json!(true), &json!("plugin")), "{row}");
    assert_eq!(row["archiveReason"]["pluginName"], "HELLO");
    core.stop().await;
}

/// The form shows a refusal at its field, and an agent corrects what it names.
#[tokio::test]
async fn a_refusal_names_what_is_wrong() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let settings = json!([{ "key": "loud", "type": "switch", "label": "Loud", "default": false }]);
    let more = json!({ "permissions": ["threads.read"], "settings": settings });
    core.ask::<Dev>(json!({ "path": written(&folder, "hello", greeter(&more)) })).await;
    let here = folder.path();
    let command = |name: &str, args: Value, cwd: &str| json!({ "name": name, "args": args, "cwd": cwd });
    let field = async |method: &str, asked: Value| {
        let problem = core.client.raw(method, &asked).await.expect_err(method);
        let data = problem.data.unwrap_or_default();
        (problem.code, data["field"].as_str().unwrap_or_default().to_string(), data["expected"].is_null())
    };
    for (method, asked, name) in [
        ("plugins.dev", json!({ "path": here.join("none") }), "path"),
        ("plugins.dev", json!({ "path": here }), "path"),
        ("plugins.command", command("none", json!([]), here.to_str().unwrap()), "name"),
        ("plugins.command", command("hello-threads", json!([]), "elsewhere"), "cwd"),
        ("plugins.setEnabled", json!({ "id": "none", "enabled": false }), "id"),
        ("plugins.setGrants", json!({ "id": "none", "grants": [] }), "id"),
        ("plugins.setGrants", json!({ "id": "hello", "grants": ["threads.read", "todos.read"] }), "grants[1]"),
        ("plugins.settings.get", json!({ "id": "none" }), "id"),
        ("plugins.settings.set", json!({ "id": "none", "values": {} }), "id"),
        ("plugins.settings.set", json!({ "id": "hello", "values": { "none": 1 } }), "values.none"),
        ("plugins.settings.set", json!({ "id": "hello", "values": { "loud": 1 } }), "values.loud"),
        ("plugins.accounts", json!({ "id": "none" }), "id"),
        ("plugins.add", json!({ "previewId": "none" }), "previewId"),
        ("plugins.checkUpdates", json!({ "id": "hello" }), "id"),
    ] {
        assert_eq!(field(method, asked.clone()).await, (code::INVALID_PARAMS, name.into(), false), "{method} {asked}");
    }
    let many = command("hello-threads", json!(vec!["a"; 300]), here.to_str().unwrap());
    assert_eq!(field("plugins.command", many).await, (code::INVALID_PARAMS, "args".into(), false));

    // The same address, on the card of an agent.
    let thread = core.thread(&folder).await.id;
    core.answer(thread, "hello").await;
    let card =
        |page: &str, url: &str| json!({ "threadId": thread, "reason": "x", "page": page, "plugin": { "url": url } });
    let first = card("plugins", "github.com/example/standup/releases/tag/v1.2.0?x=1");
    core.client.raw("settings.request", &first).await.unwrap();
    let field = async |asked: Value| {
        let problem = core.client.raw("settings.request", &asked).await.expect_err("it is refused");
        (problem.code, problem.data.unwrap_or_default()["field"].clone())
    };
    for (page, url, name) in [
        ("plugins", "https://github.com/example/standup.git", "plugin.url"),
        ("plugins", "http://example.com/standup", "plugin.url"),
        ("general", "example/standup", "page"),
    ] {
        assert_eq!(field(card(page, url)).await, (code::REFUSED, json!(name)), "{page} {url}");
    }
    core.ask::<SetEnabled>(json!({ "id": "hello", "enabled": false })).await;
    let off = core.refused::<Accounts>(json!({ "id": "hello" })).await;
    assert_eq!((off.code, off.data), (code::REFUSED, Some(json!({ "id": "hello", "enabled": false }))));
    core.stop().await;
}

/// A pool of two logins, kept in a file. `switch` makes another one the live one.
const POOL: &str = r#"echo "$*${BOITE_TOKEN:+ with a token}${BOITE_AGENT_TOKEN:+ of an agent}" >> asked
case "$1" in
list) printf '{"accounts":[{"email":"a@b.c","live":%s,"fiveHour":12.5},{"email":"d@e.f","live":%s}]}' \
    "$([ -e second ] && echo false || echo true)" "$([ -e second ] && echo true || echo false)" ;;
switch) touch second ;;
*) echo no >&2; exit 4 ;;
esac
"#;

#[tokio::test]
async fn a_pool_of_logins_changes_the_one_of_this_machine() {
    let folder = Folder::new();
    let mut core = start(&folder).await;
    let pool =
        json!({ "schema": 1, "executable": "pool", "provides": { "accountPools": { "providers": ["opencode"] } } });
    let place = written(&folder, "pool", pool);
    script(&place.join("pool"), POOL);
    core.ask::<Dev>(json!({ "path": place })).await;
    let read = json!({ "id": "pool" });
    let [first, second] = [core.ask::<Accounts>(read.clone()), core.ask::<Accounts>(read.clone())].map(async |pools| {
        let pools = json!(pools.await);
        pools[0]["accounts"].as_array().unwrap().iter().map(|one| one["active"].clone()).collect::<Vec<_>>()
    });
    assert_eq!((first.await, second.await), (vec![json!(true), json!(false)], vec![json!(true), json!(false)]));
    let change =
        |action: &str, email: Value| json!({ "id": "pool", "provider": "opencode", "action": action, "email": email });
    for wrong in [change("switch", json!("nobody")), change("switch", Value::Null), change("remove", json!("--all@x"))]
    {
        assert_eq!(core.refused::<ChangeAccount>(wrong).await.message, "plugin email must be an email address");
    }
    let failed = core.refused::<ChangeAccount>(change("remove", json!("a@b.c"))).await.message;
    assert_eq!(failed, "pool remove -opencode failed with exit code 4.");
    let pools = json!(core.ask::<ChangeAccount>(change("switch", json!("d@e.f"))).await);
    assert_eq!(
        (&pools[0]["accounts"][1]["active"], &pools[0]["provider"]),
        (&json!(true), &json!("opencode")),
        "{pools}"
    );
    let asked = fs::read_to_string(place.join("asked")).unwrap();
    let [list, remove, switch] =
        ["list -opencode -Json", "remove -opencode -Email a@b.c -Yes", "switch -opencode -Email d@e.f -Yes"];
    let expected = [list, remove, switch, list];
    assert_eq!(asked.lines().collect::<Vec<_>>(), expected, "a listing is read once a minute");
    drop(core.heard());
    core.stop().await;
}
