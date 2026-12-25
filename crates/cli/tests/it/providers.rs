//! What this machine can run: agents of every kind, played by scripts in a folder of the test.

use crate::core::{Core, Folder, install, replace, script, sh, write};
use api::{
    AccountId, Empty, code, messages,
    providers::{self, Listing, Model, Probed, Provider},
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::{env::consts::EXE_SUFFIX, fs};

/// A file of the person's own, with what `more` says besides or instead.
pub fn describe(folder: &Folder, id: &str, executable: Value, more: Value) {
    let can = json!({
        "approvals": true, "hooks": false, "checkpoint": false, "images": true, "planMode": false, "resume": true,
    });
    let mut file = json!({
        "schemaVersion": 1, "id": id, "name": id, "shortName": id, "protocol": "echo",
        "models": [{ "id": "default", "name": "Default" }], "capabilities": can, "auth": { "kind": "none" },
        "roots": ["{isolationDir}"], "profiles": { std::env::consts::OS: { "executable": executable } },
    });
    for (name, value) in more.as_object().unwrap() {
        file[name] = value.clone();
    }
    let own = folder.data().join("providers");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join(format!("{id}.json")), file.to_string()).unwrap();
}

/// A core that finds nothing but what the test put there.
pub async fn alone(folder: &Folder) -> Core {
    let at = |inside: &str| folder.path().join(inside).to_string_lossy().into_owned();
    let env = [("HOME", at("home")), ("PATH", at("bin")), ("npm_config_prefix", at("npm"))];
    Core::start_with(folder, env).await
}

fn find(listing: &Listing, id: &str) -> Option<Provider> {
    listing.loaded.iter().map(|one| one.read().unwrap()).find(|one| one.id == id)
}

fn runs(listing: &Listing, id: &str) -> bool {
    find(listing, id).unwrap().available
}

/// How many models an agent lists, beside the one it takes when none is named.
fn named(models: &api::Json<Vec<Model>>) -> usize {
    models.read().unwrap().iter().filter(|model| model.id != "default").count()
}

#[tokio::test]
async fn an_agent_is_found_wherever_its_file_says() {
    let folder = Folder::new();
    let at = |inside: &str| folder.path().join(inside);
    script(&at("bin/named"), "");
    script(&at("bin/node"), "");
    script(&at("home/tools/placed"), "");
    script(&at("data/agents/kept/releases/1.0.0/kept"), "");
    install(&folder.data(), "kept", &[&format!("kept{EXE_SUFFIX}")]);
    fs::create_dir_all(at("npm/lib/node_modules/@some/packed")).unwrap();
    fs::write(at("npm/lib/node_modules/@some/packed/run.js"), "").unwrap();
    host::make_program(&at("npm/lib/node_modules/@some/packed/run.js")).unwrap();
    let package = json!({ "name": "@some/packed", "bin": { "packed": "./run.js" } });
    fs::write(at("npm/lib/node_modules/@some/packed/package.json"), package.to_string()).unwrap();
    // None of these is what was asked for: one goes by another name, one has its program elsewhere, one has another.
    let packages = [("renamed", "@some/packed", "./run.js"), ("leaves", "leaves", "../@some/packed/run.js")];
    for (package, name, bin) in packages {
        let file = json!({ "name": name, "bin": bin }).to_string();
        write(&at("npm/lib/node_modules"), &format!("{package}/package.json"), file);
        write(&at("npm/lib/node_modules"), &format!("{package}/run.js"), "");
    }
    for (id, package) in [("renamed", "renamed"), ("leaves", "leaves"), ("nameless", "@some/packed#other")] {
        describe(&folder, id, json!([{ "kind": "npm", "value": package }]), json!({ "protocol": "acp" }));
    }
    let placed_in = |program: &str| format!("{program}{}", EXE_SUFFIX);
    // Two programs that go by the same name, one for each major version.
    script(&at("bin/twin"), &format!("echo asked >> '{}'; echo twin 2.1.0", sh(&at("asked"))));
    describe(
        &folder,
        "named",
        json!([{ "kind": "path", "value": "nowhere" }, { "kind": "path", "value": "named" }]),
        json!({}),
    );
    describe(&folder, "placed", json!([{ "kind": "file", "value": placed_in("{home}/tools/placed") }]), json!({}));
    describe(&folder, "kept", json!([{ "kind": "file", "value": placed_in("{agentsDir}/kept") }]), json!({}));
    let packed = json!([{ "kind": "npm", "value": "@some/packed#packed" }]);
    describe(&folder, "packed", packed, json!({ "protocol": "acp" }));
    describe(&folder, "inside", json!([{ "kind": "file", "value": "{npmRoot}/@some/packed/run.js" }]), json!({}));
    describe(&folder, "first", json!([{ "kind": "path", "value": "twin", "major": 1 }]), json!({}));
    // One that cannot say its version leaves the place to the next.
    script(&at("bin/silent"), "exit 1");
    let after =
        json!([{ "kind": "path", "value": "silent", "major": 2 }, { "kind": "path", "value": "twin", "major": 2 }]);
    describe(&folder, "second", after, json!({}));
    describe(&folder, "broken", json!([{ "kind": "path", "value": "named", "major": "two" }]), json!({}));
    describe(&folder, "claude", json!([]), json!({}));

    let mut core = alone(&folder).await;
    let listing = core.call::<providers::List>(Empty {}).await;
    for id in ["named", "placed", "kept", "packed", "inside"] {
        assert!(runs(&listing, id), "{id}");
        assert!(core.account(id).await.is_some(), "{id} has a login");
    }
    for id in ["renamed", "leaves", "nameless"] {
        assert!(!runs(&listing, id), "{id}");
    }
    let refused: Vec<_> = listing.rejected.iter().map(|one| (&*one.field, &*one.expected)).collect();
    let system = std::env::consts::OS;
    assert_eq!(
        refused,
        [
            (&*format!("profiles.{system}.executable[0].major"), "a positive whole number of bytes"),
            ("id", "an id no shipped provider already uses")
        ]
    );

    if !runs(&listing, "second") {
        core.hear::<providers::Updated>(|event| runs(&event.0, "second")).await;
    }
    assert!(core.account("second").await.is_some(), "it has a login once it is found");
    // What was learnt is known at once by the next reading, and by the next core.
    let listing = core.call::<providers::Reload>(Empty {}).await;
    assert!(runs(&listing, "second") && !runs(&listing, "first"));
    core.stop().await;
    let core = alone(&folder).await;
    assert!(runs(&core.call::<providers::List>(Empty {}).await, "second"));
    assert!(fs::read_to_string(at("asked")).unwrap().lines().count() <= 2);
    core.stop().await;
}

#[tokio::test]
async fn a_program_that_would_not_say_its_version_is_asked_again() {
    for restarts in [false, true] {
        let folder = Folder::new();
        let at = |inside: &str| folder.path().join(inside);
        // What it needs comes later, and its own file stays as it is.
        script(&at("bin/late"), &format!("[ -e '{}' ] && echo late 2.0.0", sh(&at("node"))));
        describe(&folder, "late", json!([{ "kind": "path", "value": "late", "major": 2 }]), json!({}));
        let mut core = alone(&folder).await;
        assert!(!runs(&core.call::<providers::List>(Empty {}).await, "late"));
        fs::write(at("node"), "").unwrap();
        let listing = if restarts {
            core.stop().await;
            core = alone(&folder).await;
            core.call::<providers::List>(Empty {}).await
        } else {
            core.call::<providers::Reload>(Empty {}).await
        };
        assert!(runs(&listing, "late"), "after a restart: {restarts}");
        core.stop().await;
    }
}

#[tokio::test]
async fn an_agent_is_added_turned_off_and_removed_while_another_works() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "/slow 200\none two three four").await;
    core.hear::<messages::Delta>(|_| true).await;

    let mine = script(&folder.path().join("mine"), "").to_string_lossy().into_owned();
    let agent = providers::LocalAgent { name: "My agent".into(), command: mine, ..Default::default() };
    let added = core.call::<providers::AddLocal>(agent.clone()).await;
    assert_eq!(added.provider_id, "my-agent");
    let again = core.client.call::<providers::AddLocal>(&agent).await.unwrap_err();
    assert_eq!((again.code, &*again.message), (code::INVALID_PARAMS, "a provider with the id my-agent already exists"));
    let other = providers::LocalAgent { name: "Other".into(), ..agent };
    let env = |name: &str, value: &str| [(name.to_string(), value.to_string())].into_iter().collect();
    let cases = [
        ("command", providers::LocalAgent { command: "./mine".into(), ..other.clone() }),
        ("command", providers::LocalAgent { command: "nowhere-at-all".into(), ..other.clone() }),
        ("args[1]", providers::LocalAgent { args: vec!["acp".into(), String::new()], ..other.clone() }),
        ("env.NOT-A-NAME", providers::LocalAgent { env: env("NOT-A-NAME", "x"), ..other.clone() }),
        ("env.KEY", providers::LocalAgent { env: env("KEY", ""), ..other }),
    ];
    for (field, wrong) in cases {
        let refused = core.client.call::<providers::AddLocal>(&wrong).await.unwrap_err();
        assert_eq!(refused.data.unwrap()["field"], field);
    }

    let switch = |on| providers::SetEnabledParams { provider_id: "echo".into(), enabled: on };
    let listing = core.call::<providers::SetEnabled>(switch(false)).await;
    assert!(!find(&listing, "echo").unwrap().enabled);
    // The turn that ran goes on to its end, and no other starts.
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let start = json!({ "threadId": thread.id, "prompt": "again" });
    let refused = core.refused::<api::turns::Start>(start).await;
    // Its name first, and by whose will: the clients offer to turn it on again only when no policy did it.
    let name = find(&listing, "echo").unwrap().name.clone();
    assert!(refused.message.starts_with(&format!("{name} is turned off on this machine")), "{}", refused.message);
    let why = refused.data.unwrap();
    assert_eq!((&why["disabled"], why.get("policy")), (&json!(true), None), "{why}");
    let can = core.ask::<api::capabilities::Get>(json!({ "threadId": thread.id })).await;
    assert_eq!(can.images.reason, Some(api::capabilities::Reason::ProviderDisabled));
    core.call::<providers::SetEnabled>(switch(true)).await;
    assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);

    let remove = |id: &str| api::installs::ProviderParams { provider_id: id.into() };
    assert!(
        core.client.call::<providers::RemoveLocal>(&remove("echo")).await.unwrap_err().message.contains("turn it off")
    );
    assert!(find(&core.call::<providers::RemoveLocal>(remove("my-agent")).await, "my-agent").is_none());
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_names_no_model_runs_on_the_usual_one() {
    let folder = Folder::new();
    let model = |id: &str, usual: bool| json!({ "id": id, "name": id, "default": usual });
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    describe(&folder, "painter", boite.clone(), json!({ "models": [model("tiny", false), model("broad", true)] }));
    describe(&folder, "poet", boite, json!({ "models": [model("ode", false), model("haiku", false)] }));
    let core = Core::start(&folder).await;
    let made = core.thread_with(&folder, "painter").await;
    assert_eq!(made.model.as_deref(), Some("broad"));
    let poet = core.thread_with(&folder, "poet").await;
    assert_eq!(poet.model.as_deref(), Some("ode"), "the first where none is said to be");

    let moved = core.change(made.id, json!({ "accountId": poet.account_id })).await;
    assert_eq!((moved.provider_id.as_str(), moved.model.as_deref()), ("poet", Some("ode")));
    let chosen = core.change(poet.id, json!({ "accountId": made.account_id, "model": "tiny" })).await;
    assert_eq!(chosen.model.as_deref(), Some("tiny"));
    core.stop().await;
}

#[tokio::test]
async fn the_agent_is_asked_for_its_models_once() {
    let folder = Folder::new();
    let system = std::env::consts::OS;
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    let models = |models: &str| {
        let profile = json!({ system: { "executable": boite, "env": { "BOITE_ECHO_MODELS": models } } });
        describe(&folder, "lister", json!([]), json!({ "profiles": profile }));
    };
    models("small large");
    let core = Core::start(&folder).await;
    let asked = |account_id: AccountId, refresh| providers::ProbeParams {
        provider_id: "lister".into(),
        account_id,
        refresh,
        revalidate: false,
        model: None,
    };
    let names = |catalog: &providers::Catalog| -> Vec<String> {
        catalog.models.read().unwrap().into_iter().map(|model| model.name).collect()
    };
    let id = core.account("lister").await.unwrap().id;
    // Two clients that ask at once are one question.
    let (one, other) =
        tokio::join!(core.call::<providers::Probe>(asked(id, false)), core.call::<providers::Probe>(asked(id, false)));
    assert_eq!((names(&one), one.probed_at), (names(&other), other.probed_at));
    assert_eq!(names(&one), ["Default", "SMALL", "LARGE"], "what the person set themselves is first");
    core.stop().await;

    models("huge");
    let mut core = Core::start(&folder).await;
    assert_eq!(names(&core.call::<providers::Probe>(asked(id, false)).await), ["Default", "SMALL", "LARGE"], "kept");
    assert_eq!(names(&core.call::<providers::Probe>(asked(id, true)).await), ["Default", "HUGE"]);
    core.hear::<Probed>(|event| event.account_id == id && event.sign_in.is_none()).await;
    let echo = core.account("echo").await.unwrap().id;
    let wrong = core.client.call::<providers::Probe>(&asked(echo, false)).await.unwrap_err();
    assert!(wrong.message.contains("not one of lister"), "{}", wrong.message);
    core.stop().await;
}

#[tokio::test]
async fn a_list_is_read_again_behind_the_answer_once_something_of_it_changed() {
    let folder = Folder::new();
    let at = folder.path().display();
    let config = folder.path().join("home/.hermes/config");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "one\n").unwrap();
    // An agent that lists what its configuration has, then what its program knows.
    let program = |first: &str, own: &str| {
        let text = format!(
            "case \"$1\" in --version) exit 0;; esac\necho asked >> '{at}/asked'\n{first}\n\
             read models < '{at}/home/.hermes/config'\n\
             export BOITE_ECHO_MODELS=\"$models{own}\"\nexec '{}' \"$@\"",
            env!("CARGO_BIN_EXE_boite")
        );
        let next = script(&folder.path().join("bin/next"), &text);
        replace(&next.with_file_name(format!("reader{EXE_SUFFIX}")), &next);
    };
    program("", "");
    let more = json!({
        "modelSources": [{ "variable": "HERMES_HOME", "path": "config" }],
        "profiles": { std::env::consts::OS: {
            "executable": [{ "kind": "path", "value": "reader" }], "isolation": { "HERMES_HOME": "{isolationDir}" },
        } },
    });
    describe(&folder, "reader", json!([]), more);
    let mut core = alone(&folder).await;
    let id = core.account("reader").await.unwrap().id;
    let asked = |refresh: bool| json!({ "providerId": "reader", "accountId": id, "refresh": refresh });
    let count = || fs::read_to_string(folder.path().join("asked")).unwrap().lines().count();
    let look = async |core: &Core| named(&core.ask::<providers::Probe>(asked(false)).await.models);
    let heard = async |core: &mut Core, many: usize| {
        core.hear::<Probed>(|event| event.account_id == id && named(&event.models) == many).await;
    };
    assert_eq!((look(&core).await, look(&core).await), (1, 1));

    fs::write(&config, "one two\n").unwrap();
    assert_eq!(look(&core).await, 1, "nobody waits for the new one");
    heard(&mut core, 2).await;
    program("", " three");
    assert_eq!(look(&core).await, 2);
    heard(&mut core, 3).await;
    assert_eq!((look(&core).await, count()), (3, 3));

    // One that does not start is left alone for a while, or until it is another one.
    program("exit 1", "");
    core.refused::<providers::Probe>(asked(true)).await;
    assert_eq!((look(&core).await, look(&core).await), (3, 3));
    program("", " three four");
    assert_eq!(look(&core).await, 3);
    heard(&mut core, 4).await;
    assert_eq!(count(), 5);

    // What it reads while it changes is a list of no time.
    program(&format!("echo more >> '{}'", config.display()), "");
    let problem = core.refused::<providers::Probe>(asked(true)).await;
    let why = "the agent or its model configuration changed twice during discovery; refresh models";
    assert_eq!((&*problem.message, look(&core).await), (why, 4));
    core.refused::<providers::Probe>(asked(true)).await;
    assert_eq!(count(), 9, "a look alone starts it no more");
    core.stop().await;
}

/// Its bytes and its dates are those of the one before, and the account has the file of the person only once its agent
/// starts.
#[cfg(unix)]
#[tokio::test]
async fn another_release_and_another_shared_file_give_another_list() {
    use crate::{accounts::add, core::soon};
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    let at = |inside: &str| folder.path().join(inside);
    let config = at("home/.hermes/config");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "one\n").unwrap();
    let text = format!(
        "case \"$1\" in --version) exit 0;; esac\necho asked >> '{}'\nread models < \"$HERMES_HOME/config\"\n\
         export BOITE_ECHO_MODELS=\"$models\"\nexec '{}' \"$@\"",
        at("asked").display(),
        env!("CARGO_BIN_EXE_boite")
    );
    script(&at("releases/1/reader"), &text);
    fs::create_dir(at("releases/2")).unwrap();
    fs::hard_link(at("releases/1/reader"), at("releases/2/reader")).unwrap();
    let lead = |release: &str| {
        symlink(at(release), at("bin/next")).unwrap();
        fs::rename(at("bin/next"), at("bin/reader")).unwrap();
    };
    lead("releases/1/reader");
    let more = json!({
        "modelSources": [{ "variable": "HERMES_HOME", "path": "config" }],
        "shared": [{ "variable": "HERMES_HOME", "paths": ["config"] }],
        "profiles": { std::env::consts::OS: {
            "executable": [{ "kind": "path", "value": "reader" }], "isolation": { "HERMES_HOME": "{isolationDir}" },
        } },
    });
    describe(&folder, "reader", json!([]), more);
    let mut core = alone(&folder).await;
    let id = add(&core, "reader", true).await.id;
    let asked = json!({ "providerId": "reader", "accountId": id, "refresh": false });
    let look = async |core: &Core| named(&core.ask::<providers::Probe>(asked.clone()).await.models);
    let count = || fs::read_to_string(at("asked")).unwrap().lines().count();
    assert_eq!((look(&core).await, look(&core).await, count()), (1, 1, 1));

    fs::write(&config, "one two\n").unwrap();
    assert_eq!(look(&core).await, 1);
    core.hear::<Probed>(|event| event.account_id == id && named(&event.models) == 2).await;
    assert_eq!((look(&core).await, count()), (2, 2));

    lead("releases/2/reader");
    assert_eq!(look(&core).await, 2);
    soon("the other program is asked", async || count() == 3).await;
    core.stop().await;
}

/// Windows starts many programs with a script, which would take the arguments apart.
#[cfg(windows)]
#[tokio::test]
async fn a_launcher_script_is_no_program_to_add() {
    let folder = Folder::new();
    let script = folder.path().join("bin").join("mine.cmd");
    write(folder.path(), "bin/mine.cmd", "@echo off\r\n");
    let core = Core::start(&folder).await;
    let asked = |command: &str| json!({ "name": "Mine", "command": command, "args": [], "env": {} });
    let found = core.refused::<providers::AddLocal>(asked("mine")).await;
    let why = format!("mine on PATH is the launcher script {}: enter the program it starts", script.display());
    assert_eq!(found.message.to_lowercase(), why.to_lowercase());
    assert_eq!(found.data.unwrap()["field"], "command");
    let named = core.refused::<providers::AddLocal>(asked(&script.display().to_string())).await;
    let why = format!("{} is a launcher script, which Boite cannot start without a shell", script.display());
    assert_eq!(named.message, why);
    core.stop().await;
}
