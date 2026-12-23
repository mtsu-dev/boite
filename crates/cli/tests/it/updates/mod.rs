//! Agents kept up to date: by the npm that installed them, by their own updater, or by Boite.

mod left;
#[cfg(unix)]
mod places;

use crate::{
    core::{Core, Folder, script, sh, soon},
    installs::{RUN, installed, listed, offer, program, releases, sha256},
    internet::Internet,
    providers::describe,
};
use api::{
    Empty, Refresh, ThreadId, Time,
    installs::{
        AgentUpdate, CatalogsDropped, Install, InstallState, Phase, ProviderParams, Route, Skip, SkipParams, Update,
        UpdateState, Updates, UpdatesChanged,
    },
    messages::{Delta, Role},
    providers, scheduler, settings,
    threads::{Snooze, SnoozeParams},
    turns::{Stop, StopParams, TurnStatus},
};
use serde_json::json;
use std::{env::consts::EXE_SUFFIX, fs, path::Path, time::Duration};

/// An agent that says it is of the version in the file beside it, and works as the test agent does. Its version 3 is
/// broken.
fn agent(place: &Path) {
    let boite = env!("CARGO_BIN_EXE_boite");
    let text = format!(
        "read -r version < \"$0.version\"\n\
         [ $version != 3.0.0 ] || exit 1\n\
         [ \"$1\" = --version ] && echo theirs $version && exit\n\
         exec '{boite}' \"$@\""
    );
    script(place, &text);
    fs::write(place.with_extension("version"), "1.0.0\n").unwrap();
}

/// An npm that notes what it is told, waits for the file `go`, and installs `@some/agent`. On Windows a variable that is
/// set again keeps the capitals it had, and this shell knows it by those alone.
fn npm(folder: &Path) {
    let folder = sh(folder);
    let text = format!(
        "echo \"$@\" >> '{folder}/npm.log'\n\
         while [ ! -e '{folder}/go' ]; do /bin/sleep 0.02; done\n\
         echo unpacking\n\
         at=\"${{npm_config_prefix:-$NPM_CONFIG_PREFIX}}/lib/node_modules/@some/agent/run\"\n\
         echo \"${{4##*@}}\" > \"$at.version\"\n\
         /usr/bin/touch \"$at{EXE_SUFFIX}\""
    );
    script(Path::new(&format!("{folder}/bin/npm")), &text);
}

pub async fn start(folder: &Folder, internet: &Internet) -> Core {
    let at = |inside: &str| folder.path().join(inside).to_string_lossy().into_owned();
    let env = [
        ("HOME", at("home")),
        ("PATH", at("bin")),
        ("npm_config_prefix", at("npm")),
        ("BOITE_WEB", internet.address.clone()),
    ];
    Core::start_with(folder, env).await
}

/// A core whose agent `theirs` is being updated until there is a file `go`: its turns wait.
pub async fn busy_with_an_update(folder: &Folder, internet: &Internet) -> Core {
    let core = behind(folder, internet).await;
    is_updated(&core, folder).await;
    core
}

/// A core whose agent `theirs` has a newer release.
async fn behind(folder: &Folder, internet: &Internet) -> Core {
    agent(&folder.path().join("npm/lib/node_modules/@some/agent/run"));
    npm(folder.path());
    let profile = json!({
        "executable": [{ "kind": "file", "value": format!("{{npmRoot}}/@some/agent/run{EXE_SUFFIX}") }],
        "update": { "args": ["update"], "latestNpm": "@some/agent" },
    });
    describe(folder, "theirs", json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
    internet.put("registry.npmjs.org/@some%2Fagent/latest", r#"{ "version": "2.0.0" }"#);
    let core = start(folder, internet).await;
    refresh(&core).await;
    core
}

/// The update of that agent begins.
async fn is_updated(core: &Core, folder: &Folder) {
    core.call::<Update>(named("theirs")).await;
    soon("npm is started", async || folder.path().join("npm.log").exists()).await;
}

async fn refresh(core: &Core) -> Vec<AgentUpdate> {
    core.call::<Updates>(Refresh { refresh: true }).await
}

fn row(rows: &[AgentUpdate], id: &str) -> AgentUpdate {
    rows.iter().find(|row| row.provider_id == id).unwrap_or_else(|| panic!("no {id} in {rows:?}")).clone()
}

/// The row of an agent, once it is as `wanted`.
async fn seen(core: &mut Core, id: &str, wanted: impl Fn(&AgentUpdate) -> bool) -> AgentUpdate {
    row(&core.hear::<UpdatesChanged>(|event| wanted(&row(&event.0, id))).await.0, id)
}

fn named(id: &str) -> ProviderParams {
    ProviderParams { provider_id: id.into() }
}

/// The time of the next look at the agents comes. A timer that is set wakes the others.
async fn is_time(core: &Core, folder: &Folder) {
    folder.journal().execute(r#"UPDATE timers SET at = 0 WHERE what = '"Updates"'"#, ()).unwrap();
    let thread_id = core.thread(folder).await.id;
    let until = Some(Time::now() + Duration::from_secs(3600));
    core.call::<Snooze>(SnoozeParams { thread_id, until }).await;
}

#[tokio::test]
async fn an_agent_of_the_person_is_updated_while_its_prompts_wait() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let run = folder.path().join("npm/lib/node_modules/@some/agent/run");
    let log = || fs::read_to_string(folder.path().join("npm.log")).unwrap_or_default();
    agent(&run);
    npm(folder.path());
    let profile = json!({
        "executable": [{ "kind": "file", "value": format!("{{npmRoot}}/@some/agent/run{EXE_SUFFIX}") }],
        "update": { "args": ["update"], "latestNpm": "@some/agent" },
    });
    describe(&folder, "theirs", json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
    let registry = "registry.npmjs.org/@some%2Fagent/latest";
    internet.put(registry, r#"{ "version": "2.0.0" }"#);

    let mut core = start(&folder, &internet).await;
    let quiet = row(&core.call::<Updates>(Refresh::default()).await, "theirs");
    assert_eq!((quiet.latest, quiet.checked_at, internet.asked(registry).len()), (None, None, 0));
    let found = row(&refresh(&core).await, "theirs");
    assert_eq!((found.route, found.state, found.pending), (Route::Own, UpdateState::Idle, true));
    assert_eq!((found.current.as_deref(), found.latest.as_deref()), (Some("1.0.0"), Some("2.0.0")));
    for (version, pending) in [(Some("2.0.0".to_string()), false), (None, true)] {
        let skipped = core.call::<Skip>(SkipParams { provider_id: "theirs".into(), version }).await;
        assert_eq!(skipped.pending, pending);
    }

    // One conversation works, and the core goes down meanwhile. The next one goes on waiting.
    let (at_work, waits) = (core.thread_with(&folder, "theirs").await, core.thread_with(&folder, "theirs").await);
    core.prompt(at_work.id, "/slow 300\none two three four five six").await;
    core.hear::<Delta>(|_| true).await;
    let waiting = core.call::<Update>(named("theirs")).await;
    assert_eq!((waiting.state, waiting.waiting_for), (UpdateState::Updating, Some(1)));
    assert_eq!(waiting.waiting_thread_ids, Some(vec![at_work.id]));
    core.crash().await;
    // It is asked for since long ago, as when an agent works all day.
    let since = "UPDATE documents SET data = json_set(data, '$.theirs.asked.since', 1) WHERE id = 'updates'";
    assert_eq!(folder.journal().execute(since, []).unwrap(), 1);
    assert_eq!(log(), "");
    let core = start(&folder, &internet).await;
    assert_eq!(row(&core.call::<Updates>(Refresh::default()).await, "theirs").state, UpdateState::Updating);
    soon("npm is started", async || !log().is_empty()).await;
    let again = core.client.call::<Update>(&named("theirs")).await.unwrap_err();
    assert_eq!(again.message, "theirs is already updating");
    // From here on nothing of the agent starts.
    let second = core.prompt(waits.id, "and me").await;
    let schedule = core.call::<scheduler::Get>(Empty {}).await;
    assert_eq!((second.status, schedule.running.len(), schedule.queued.len()), (TurnStatus::Queued, 0, 1));

    // It goes down in the middle. What npm does goes on, and so does what waits for it.
    core.crash().await;
    let mut core = start(&folder, &internet).await;
    let rows = core.call::<Updates>(Refresh::default()).await;
    assert_eq!(row(&rows, "theirs").state, UpdateState::Updating);
    assert_eq!(core.call::<scheduler::Get>(Empty {}).await.queued.len(), 1);
    core.open(waits.id).await;
    fs::write(folder.path().join("go"), "").unwrap();
    core.hear::<CatalogsDropped>(|event| event.provider_ids == ["theirs"]).await;
    let done = seen(&mut core, "theirs", |row| row.state != UpdateState::Updating).await;
    assert_eq!((done.state, done.current.as_deref(), done.pending), (UpdateState::Idle, Some("2.0.0"), false));
    assert_eq!(core.finished(second.id).await.status, TurnStatus::Done);
    assert_eq!(log(), "install -g --allow-scripts=@some/agent @some/agent@2.0.0\n");

    // A release that does not start is taken back, by itself as it came.
    internet.put(registry, r#"{ "version": "3.0.0" }"#);
    let automatic = json!({ "autoUpdateHarnesses": true });
    core.call::<settings::Set>(automatic.as_object().unwrap().clone()).await;
    assert!(row(&refresh(&core).await, "theirs").pending);
    is_time(&core, &folder).await;
    let failed = seen(&mut core, "theirs", |row| row.state == UpdateState::Failed).await;
    let message = failed.message.as_ref().unwrap();
    assert!(message.starts_with("`npm install -g @some/agent@3.0.0` left theirs unable to start ("), "{message}");
    assert!(message.ends_with("; Boite put back 2.0.0; Boite skips 3.0.0 until a newer release"), "{message}");
    assert_eq!((failed.current.as_deref(), failed.skipped.as_deref()), (Some("2.0.0"), Some("3.0.0")));
    assert!(
        !failed.pending
            && log().ends_with("@some/agent@3.0.0\ninstall -g --allow-scripts=@some/agent @some/agent@2.0.0\n")
    );
    core.stop().await;
}

#[tokio::test]
async fn an_agent_updates_itself_and_its_reasons_are_told() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let at = sh(folder.path());
    // It keeps its version in a file, which it changes once it is allowed to.
    fs::write(folder.path().join("version"), "1.0.0").unwrap();
    let solo = format!(
        "case \"$1\" in\n\
         --version) echo asked >> '{at}/asked'; read version < '{at}/version'; echo \"solo v$version\";;\n\
         check) echo 'looking'; echo '{{ \"latestVersion\": \"1.2.0\" }}';;\n\
         update) echo \"$HOW\" > '{at}/how'\n\
         [ -e '{at}/no' ] && {{ echo working; echo 'error: the disk is locked' >&2; echo bye; exit 1; }}\n\
         [ -e '{at}/shy' ] && {{ echo 'o  Update skipped: permission denied'; echo; echo 'T  Done'; exit; }}\n\
         echo 1.2.0 > '{at}/version';;\n\
         esac"
    );
    script(&folder.path().join("bin/solo"), &solo);
    script(&folder.path().join("bin/lost"), "echo 1.0.0");
    let with = |id: &str, update| {
        let place = json!([{ "kind": "path", "value": id, "updateEnv": { "HOW": "by hand" } }]);
        let profile = json!({ "executable": place, "update": update });
        describe(&folder, id, json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
    };
    with("solo", json!({ "args": ["update"], "latestArgs": ["check"] }));
    with("lost", json!({ "args": ["update"], "latestNpm": "nobody-has-it" }));

    let mut core = start(&folder, &internet).await;
    let rows = refresh(&core).await;
    let lost = row(&rows, "lost");
    assert_eq!((lost.state, lost.failed_phase, lost.pending), (UpdateState::Failed, Some(Phase::Check), false));
    assert_eq!(lost.message.unwrap(), "the npm registry answered 404 for nobody-has-it");
    assert!(row(&rows, "solo").pending);

    // It fails, then ends well with nothing done, then does it.
    let (no, shy) = (folder.path().join("no"), folder.path().join("shy"));
    fs::write(&no, "").unwrap();
    fs::write(&shy, "").unwrap();
    let reasons = [
        "`update` exited with 1: error: the disk is locked",
        "solo ran its updater and still reports 1.0.0: Update skipped: permission denied",
    ];
    for (reason, file) in reasons.into_iter().zip([no, shy]) {
        core.call::<Update>(named("solo")).await;
        let failed = seen(&mut core, "solo", |row| row.message.as_deref() == Some(reason)).await;
        assert_eq!((failed.failed_phase, failed.pending), (Some(Phase::Install), true));
        fs::remove_file(file).unwrap();
    }
    core.call::<Update>(named("solo")).await;
    let done = seen(&mut core, "solo", |row| row.current.as_deref() == Some("1.2.0")).await;
    assert_eq!((done.state, done.message, done.pending), (UpdateState::Idle, None, false));
    assert_eq!(fs::read_to_string(folder.path().join("how")).unwrap(), "by hand\n");
    let refused = core.client.call::<Update>(&named("solo")).await.unwrap_err();
    assert_eq!(refused.message, "solo is already on its newest known version");
    core.stop().await;

    // The next core knows all that without asking anybody.
    let asked = || fs::read_to_string(folder.path().join("asked")).unwrap().lines().count();
    let before = asked();
    let core = start(&folder, &internet).await;
    let known = row(&core.call::<Updates>(Refresh::default()).await, "solo");
    assert_eq!((known.current, known.latest), (Some("1.2.0".into()), Some("1.2.0".into())));
    assert!(known.checked_at.is_some() && asked() == before);
    core.stop().await;
}

/// What the core said by itself in a conversation, as a person reads it.
async fn notes(core: &Core, thread: ThreadId) -> Vec<String> {
    let messages = core.messages(thread).await;
    let own = messages.iter().filter(|message| message.head.role == Role::System);
    own.map(|message| json!(message.parts[0])["displayText"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_turn_stands_still_while_its_agent_is_updated() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let at = sh(folder.path());
    fs::write(folder.path().join("version"), "1.0.0").unwrap();
    let solo = format!(
        "case \"$1\" in\n\
         --version) read version < '{at}/version'; echo \"solo v$version\";;\n\
         update) echo > '{at}/began'; while [ ! -e '{at}/go' ]; do /bin/sleep 0.02; done\n\
         echo 1.2.0 > '{at}/version';;\n\
         *) exec '{}' \"$@\";;\n\
         esac",
        env!("CARGO_BIN_EXE_boite")
    );
    script(&folder.path().join("bin/solo"), &solo);
    let profile = json!({ "executable": [{ "kind": "path", "value": "solo" }], "update": { "args": ["update"] } });
    describe(&folder, "solo", json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));

    let core = start(&folder, &internet).await;
    let (kept, stopped) = (core.thread_with(&folder, "solo").await.id, core.thread_with(&folder, "solo").await.id);
    // Neither makes its call before the update waits for it.
    let hold = format!("while [ ! -e '{at}/asked' ]; do /bin/sleep 0.02; done");
    let hold = script(&folder.path().join("bin/hold"), &hold);
    let work = format!("/run {}\n/tool the build\n/pause 60000", hold.display());
    let first = core.prompt(kept, &work).await;
    core.prompt(stopped, &work).await;
    // Both began before the update, so both are waited for, and neither call is cut.
    assert_eq!(core.call::<Update>(named("solo")).await.waiting_for, Some(2));
    fs::write(folder.path().join("asked"), "").unwrap();
    soon("the updater is started", async || folder.path().join("began").exists()).await;
    assert_eq!(core.call::<scheduler::Get>(Empty {}).await.running.len(), 2);
    let answer = &core.messages(kept).await[1];
    assert_eq!(json!(answer.parts)[0]["output"], "the build", "{answer:?}");

    let paused = ["Paused while solo updates"];
    assert!(core.call::<Stop>(StopParams { thread_id: stopped, expected_turn_id: None }).await.stopped);
    assert_eq!(notes(&core, stopped).await, paused);
    let running = core.call::<scheduler::Get>(Empty {}).await.running;
    assert_eq!(running.iter().map(|turn| turn.turn_id).collect::<Vec<_>>(), [first.id]);

    // It stands still through a crash too.
    core.crash().await;
    let mut core = start(&folder, &internet).await;
    core.open(kept).await;
    assert_eq!(notes(&core, kept).await, paused);
    fs::write(folder.path().join("go"), "").unwrap();
    assert_eq!(core.finished(first.id).await.status, TurnStatus::Done);
    assert_eq!(notes(&core, kept).await, [paused[0], "Resumed after the solo 1.2.0 update"]);
    assert!(core.last_words(kept).await.contains("Continue the task where you stopped."));
    core.stop().await;
}

#[tokio::test]
async fn a_release_of_boite_follows_its_publisher() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let (old, new) = (program("old"), program("the new one"));
    let latest = json!({
        "versionUrl": "https://dl.test/latest", "manifest": "https://dl.test/{version}/manifest.json",
        "platform": "here", "url": "https://dl.test/{version}/run",
    });
    offer(&folder, "kept", "1.0.0", &old, old.len(), json!({ "format": "binary", "latest": latest }));
    internet.put("dl.test/kept-1.0.0", old);
    let mut core = internet.core(&folder).await;
    // It looks by itself soon, not at once.
    let sql = r#"SELECT at FROM timers WHERE what = '"Updates"'"#;
    let first = Time(folder.journal().query_row(sql, (), |row| row.get(0)).unwrap());
    assert!((500..=600).contains(&(first - Time::now()).as_secs()), "{first:?}");
    // Nobody says which is the last: the one Boite knows is good.
    core.call::<Install>(named("kept")).await;
    let done = installed(&mut core, "kept").await;
    assert!(matches!(&done, InstallState::Installed { version, .. } if version == "1.0.0"), "{done:?}");
    let quiet = row(&refresh(&core).await, "kept");
    assert_eq!((quiet.state, quiet.latest.as_deref(), quiet.pending), (UpdateState::Idle, Some("1.0.0"), false));

    let entry = json!({ "binary": RUN, "checksum": sha256(&new), "size": new.len() });
    let manifest = json!({ "version": "1.1.0", "platforms": { "here": entry } });
    internet.put("dl.test/latest", "1.1.0\n");
    internet.put("dl.test/1.1.0/manifest.json", manifest.to_string());
    internet.put("dl.test/1.1.0/run", new);
    let found = row(&refresh(&core).await, "kept");
    assert_eq!(
        (found.route, found.current.as_deref(), found.latest.as_deref()),
        (Route::Managed, Some("1.0.0"), Some("1.1.0"))
    );
    assert!(found.pending);
    let available = listed(&core.call::<providers::List>(Empty {}).await, "kept")["install"]["available"].clone();
    assert_eq!(available, "1.1.0");
    assert_eq!(core.call::<Update>(named("kept")).await.state, UpdateState::Updating);
    let is_done = |row: &AgentUpdate| row.state == UpdateState::Idle && row.current.as_deref() == Some("1.1.0");
    assert!(!seen(&mut core, "kept", is_done).await.pending);
    assert_eq!(releases(&folder, "kept"), [folder.data().join("agents/kept/releases/1.1.0")]);
    core.stop().await;
}
