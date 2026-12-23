//! What this machine can run: agents of every kind, played by scripts in a folder of the test.

use crate::core::{Core, Folder, script, sh, write};
use api::{
    AccountId, Empty, code, messages,
    providers::{self, Listing, Probed, Provider},
    turns::TurnStatus,
};
use serde_json::{Value, json};
use std::fs;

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

#[tokio::test]
async fn an_agent_is_found_wherever_its_file_says() {
    let folder = Folder::new();
    let at = |inside: &str| folder.path().join(inside);
    script(&at("bin/named"), "");
    script(&at("bin/node"), "");
    script(&at("home/tools/placed"), "");
    script(&at("data/agents/kept/1.0.0/kept"), "");
    fs::write(at("data/agents/kept/.in-use"), r#"{ "version": "1.0.0", "installedAt": 1 }"#).unwrap();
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
    let placed_in = |program: &str| format!("{program}{}", std::env::consts::EXE_SUFFIX);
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
    describe(&folder, "second", json!([{ "kind": "path", "value": "twin", "major": 2 }]), json!({}));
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
    assert_eq!(again.code, code::INVALID_PARAMS);
    let relative = providers::LocalAgent { name: "Other".into(), command: "./mine".into(), ..agent };
    assert!(core.client.call::<providers::AddLocal>(&relative).await.is_err());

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
        core.client.call::<providers::RemoveLocal>(&remove("echo")).await.unwrap_err().message.contains("Turn it off")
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
