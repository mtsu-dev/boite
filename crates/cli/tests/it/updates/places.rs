//! Agents that npm did not install, and what cannot be replaced where it is.

use super::{named, refresh, row, seen};
use crate::{
    core::{Core, Folder, script, sh},
    installs::tgz,
    internet::Internet,
    providers::describe,
};
use api::installs::{AgentUpdate, Route, Skip, SkipParams, Update, UpdateState, UpdatesChanged};
use base64::{Engine, prelude::BASE64_STANDARD};
use ring::digest::{SHA512, digest};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// An agent of a file of the test, with how it is updated.
fn with(folder: &Folder, id: &str, place: Value, update: Value) {
    let profile = json!({ "executable": [place], "update": update });
    describe(folder, id, json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
}

async fn failed(core: &mut Core, id: &str) -> String {
    core.heard();
    core.call::<Update>(named(id)).await;
    seen(core, id, |row| row.state == UpdateState::Failed).await.message.unwrap()
}

#[tokio::test]
async fn a_copy_that_no_installer_brought_is_replaced_by_the_program_of_the_release() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let solo = folder.path().join("bin/solo");
    fs::create_dir_all(solo.parent().unwrap()).unwrap();
    // It has to be a real program that tells its version: a script is not what a release takes the place of.
    fs::copy("/bin/bash", &solo).unwrap();
    let processor = if std::env::consts::ARCH == "x86_64" { "x64" } else { "arm64" };
    let package = format!("@some/solo-{processor}");
    let alone = json!({ "npm": "@some/solo-{arch}", "path": "package/bin/solo" });
    let update = json!({ "args": ["update"], "latestNpm": "solo", "standalone": alone });
    with(&folder, "solo", json!({ "kind": "path", "value": "solo" }), update);
    let publish = |version: &str, text: &str, announced: Option<&[u8]>| {
        let archive = tgz(&[("package/bin/solo", text.as_bytes(), b'0')]);
        let digest = BASE64_STANDARD.encode(digest(&SHA512, announced.unwrap_or(&archive)));
        let place = format!("registry.npmjs.org/{package}/-/{version}.tgz");
        let dist = json!({ "tarball": format!("https://{place}"), "integrity": format!("sha512-{digest}") });
        let about = json!({ "name": package, "version": version, "dist": dist });
        internet.put("registry.npmjs.org/solo/latest", json!({ "version": version }).to_string());
        internet.put(&format!("registry.npmjs.org/{}/{version}", package.replace('/', "%2F")), about.to_string());
        internet.put(&place, archive);
    };

    let mut core = super::start(&folder, &internet).await;
    publish("90.0.0", "exit 1", Some(b"something else"));
    let found = row(&refresh(&core).await, "solo");
    assert!(found.route == Route::Own && found.pending, "{found:?}");
    let before = found.current.unwrap();
    let message = failed(&mut core, "solo").await;
    assert!(
        message.contains(" hashes to sha512-") && message.contains(", the npm registry named sha512-"),
        "{message}"
    );

    // A release that does not start is undone, and not offered again.
    publish("90.0.0", "exit 1", None);
    let message = failed(&mut core, "solo").await;
    assert!(message.starts_with(&format!("{package}@90.0.0 put in place of ")), "{message}");
    assert!(
        message.contains(" did not start (") && message.contains(&format!("; Boite put back {before}")),
        "{message}"
    );
    let again = row(&refresh(&core).await, "solo");
    assert_eq!((again.current, again.skipped.as_deref(), again.pending), (Some(before), Some("90.0.0"), false));

    publish("90.1.0", "#!/bin/sh\necho solo 90.1.0", None);
    refresh(&core).await;
    core.call::<Update>(named("solo")).await;
    let done = seen(&mut core, "solo", |row| row.current.as_deref() == Some("90.1.0")).await;
    assert_eq!((done.state, done.pending), (UpdateState::Idle, false));
    let names = fs::read_dir(solo.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name());
    assert_eq!(names.collect::<Vec<_>>(), ["solo"], "nothing stays beside it");
    core.stop().await;
}

/// The package of Codex starts a Node that starts the program. It works without that Node, but only its launcher tells
/// it how it was installed.
#[tokio::test]
async fn a_launcher_is_there_for_the_updater_alone() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let (system, target) =
        if cfg!(target_os = "macos") { ("darwin", "apple-darwin") } else { ("linux", "unknown-linux-musl") };
    let (short, processor) = if cfg!(target_arch = "x86_64") { ("x64", "x86_64") } else { ("arm64", "aarch64") };
    let packages = folder.path().join("home/.bun/install/global/node_modules/@openai");
    let program = packages.join(format!("codex-{system}-{short}/vendor/{processor}-{target}/bin/codex"));
    let (launcher, at) = (packages.join("codex/bin/codex.js"), sh(folder.path()));
    script(&launcher, &format!("HOW=bun exec '{}' \"$@\"", program.display()));
    let text = format!(
        "case \"$1\" in\n\
         --version) echo \"asked by ${{HOW:-Boite}}\" >> '{at}/asked'; read version < '{at}/version'; echo codex $version;;\n\
         update) echo \"updated by ${{HOW:-Boite}}\" >> '{at}/asked'; echo 1.2.0 > '{at}/version';;\n\
         esac"
    );
    script(&program, &text);
    fs::write(folder.path().join("version"), "1.0.0\n").unwrap();
    fs::create_dir_all(folder.path().join("bin")).unwrap();
    std::os::unix::fs::symlink(&launcher, folder.path().join("bin/codex")).unwrap();
    with(
        &folder,
        "mine",
        json!({ "kind": "path", "value": "codex" }),
        json!({ "args": ["update"], "latestNpm": "it" }),
    );
    internet.put("registry.npmjs.org/it/latest", json!({ "version": "1.2.0" }).to_string());

    let mut core = super::start(&folder, &internet).await;
    let found = row(&refresh(&core).await, "mine");
    assert_eq!((found.route, found.current.as_deref(), found.pending), (Route::Own, Some("1.0.0"), true));
    core.call::<Update>(named("mine")).await;
    seen(&mut core, "mine", |row| row.state == UpdateState::Idle && row.current.as_deref() == Some("1.2.0")).await;
    let asked = fs::read_to_string(folder.path().join("asked")).unwrap();
    assert!(asked.contains("updated by bun\n") && !asked.contains("asked by bun"), "{asked}");
    core.stop().await;
}

/// As a system puts before every agent, to have them all take less.
#[tokio::test]
async fn an_agent_behind_a_wrapper_is_updated_where_it_is() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let at = |inside: &str| folder.path().join(inside);
    let run = at("theirs/lib/node_modules/@some/agent/run");
    super::agent(&run);
    super::npm(folder.path());
    fs::write(at("go"), "").unwrap();
    fs::create_dir_all(at("theirs/bin")).unwrap();
    std::os::unix::fs::symlink(&run, at("theirs/bin/wrapped")).unwrap();
    let text = format!("echo \"$@\" >> '{}'\nexec '{}' \"$@\"", at("asked").display(), run.display());
    script(&at("shims/wrapped"), &text);
    let place = json!({ "kind": "path", "value": "wrapped" });
    with(&folder, "mine", place, json!({ "args": ["update"], "latestNpm": "@some/agent" }));
    internet.put("registry.npmjs.org/@some%2Fagent/latest", json!({ "version": "2.0.0" }).to_string());

    let text = |inside: &str| at(inside).to_string_lossy().into_owned();
    let env = [
        ("HOME", text("home")),
        ("PATH", ["shims", "bin", "theirs/bin"].map(text).join(":")),
        // That of the core is another one.
        ("npm_config_prefix", text("npm")),
        ("BOITE_WEB", internet.address.clone()),
    ];
    let mut core = Core::start_with(&folder, env).await;
    let found = row(&refresh(&core).await, "mine");
    assert_eq!((found.route, found.current.as_deref(), found.pending), (Route::Own, Some("1.0.0"), true));

    // Updated in a terminal: the wrapper stays as it was.
    super::agent(&run);
    fs::write(run.with_extension("version"), "1.1.0\n").unwrap();
    assert_eq!(row(&refresh(&core).await, "mine").current.as_deref(), Some("1.1.0"));

    core.heard();
    core.call::<Update>(named("mine")).await;
    let done = seen(&mut core, "mine", |row| row.state != UpdateState::Updating).await;
    assert_eq!((done.state, done.current.as_deref(), done.message), (UpdateState::Idle, Some("2.0.0"), None));
    let told = fs::read_to_string(at("npm.log")).unwrap();
    assert_eq!(told, "install -g --allow-scripts=@some/agent @some/agent@2.0.0\n");
    assert!(!at("npm/lib").exists(), "it is not installed a second time");
    assert!(fs::read_to_string(at("asked")).unwrap().ends_with("--version\n"), "it still starts through the wrapper");
    core.stop().await;
}

#[tokio::test]
async fn agents_of_a_phone_are_updated_by_its_package_manager() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let home = host::real(folder.path().join("home")).unwrap_or_else(|_| folder.path().join("home"));
    let log = || fs::read_to_string(home.join("log")).unwrap_or_default();
    let at = home.display();
    for id in ["one", "two", "three"] {
        script(&home.join("bin").join(id), &format!("read version < '{at}/{id}'; echo \"$version\""));
        fs::write(home.join(id), "1.0.0").unwrap();
        let info = home.join("var/lib/dpkg/info");
        fs::create_dir_all(&info).unwrap();
        let real = host::real(&home).unwrap().join("bin").join(id);
        // The name of a package is not always that of its program.
        fs::write(info.join(format!("agent-{id}.list")), format!("/.\n{}\n", real.display())).unwrap();
        let place = json!({ "kind": "file", "value": format!("{{home}}/bin/{id}") });
        with(&folder, id, place, json!({ "args": ["update"], "latestNpm": "nobody-has-it" }));
    }
    let apt = "echo \"$@\" >> '{at}/log'\n\
               /bin/mkdir '{at}/lock' || { echo 'E: Could not get lock'; exit 100; }\n\
               case \"$1\" in update) [ -e '{at}/no' ] && echo 'E: Failed to fetch it';; \
               install) for last; do :; done; /bin/sleep 0.5; echo 1.2.0 > \"{at}/${last#agent-}\";; esac\n\
               /bin/rmdir '{at}/lock'";
    script(&home.join("bin/apt-get"), &apt.replace("{at}", &at.to_string()));
    script(&home.join("bin/apt-cache"), "echo \"$2:\"; echo '  Installed: 1.0.0'; echo '  Candidate: 1:1.2.0-2'");

    let mut core = super::start(&folder, &internet).await;
    let rows = refresh(&core).await;
    let seen_by = |row: AgentUpdate| (row.current.unwrap(), row.latest.unwrap(), row.pending);
    for id in ["one", "two"] {
        assert_eq!(seen_by(row(&rows, id)), ("1.0.0".into(), "1.2.0".into(), true));
    }
    assert_eq!(log(), "update\n", "one look reads the list once");
    core.call::<Update>(named("two")).await;
    seen(&mut core, "two", |row| row.current.as_deref() == Some("1.2.0")).await;
    let upgrade =
        "install --only-upgrade -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold agent-two";
    assert_eq!(log(), format!("update\nupdate\n{upgrade}\n"));
    // It works on one at a time.
    for id in ["one", "three"] {
        core.call::<Update>(named(id)).await;
    }
    let both = |rows: &[AgentUpdate]| ["one", "three"].map(|id| row(rows, id));
    let is_over = |row: &AgentUpdate| row.state == UpdateState::Failed || row.current.as_deref() == Some("1.2.0");
    let rows = core.hear::<UpdatesChanged>(|event| both(&event.0).iter().all(is_over)).await.0;
    assert_eq!(both(&rows).map(|row| row.message), [None, None]);
    // A list that did not come is no news.
    fs::write(home.join("no"), "").unwrap();
    let blind = row(&refresh(&core).await, "one");
    assert_eq!(blind.message.unwrap(), "`apt-get update` could not read the package index: E: Failed to fetch it");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_npm_could_not_replace_is_left_alone() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let packages = folder.path().join("npm/lib/node_modules");
    script(&packages.join("agent/run"), "[ \"$1\" = --version ] && echo 1.0.0");
    script(&folder.path().join("bin/npm"), "exit 1");
    let place = json!({ "kind": "file", "value": "{npmRoot}/agent/run" });
    with(&folder, "theirs", place, json!({ "args": ["update"], "latestNpm": "agent" }));
    internet.put("registry.npmjs.org/agent/latest", r#"{ "version": "2.0.0" }"#);
    close(&packages, 0o555);
    if host::can_write(&packages) {
        // An administrator writes anywhere.
        return;
    }
    let mut core = super::start(&folder, &internet).await;
    assert!(row(&refresh(&core).await, "theirs").pending);
    let message = failed(&mut core, "theirs").await;
    assert!(message.starts_with("theirs is installed under ") && message.contains(" cannot write "), "{message}");
    assert!(message.contains(", so its updater cannot replace it. Install it under an npm prefix "), "{message}");
    close(&packages, 0o755);

    // What npm says of its own failure, and the agent is as it was.
    let message = failed(&mut core, "theirs").await;
    assert_eq!(message, "`npm install -g agent@2.0.0` exited with 1");
    let params = SkipParams { provider_id: "theirs".into(), version: Some("2.0.0".into()) };
    assert_eq!(core.call::<Skip>(params).await.current.as_deref(), Some("1.0.0"));
    core.stop().await;
}

fn close(folder: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
}
