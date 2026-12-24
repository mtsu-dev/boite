//! A plugin from a repository or from the list: read, brought, kept up to date, and gone.

use super::*;
use crate::{
    commands::boite,
    core::{program, soon},
    installs::sha256,
    internet::Internet,
};
use api::plugins::{Accounts, Add, Cancel, CheckUpdates, Dev, Inspect, Install, List, Uninstall};
use std::env::consts::EXE_SUFFIX;

const HERE: &str = if cfg!(target_arch = "x86_64") { "x64" } else { "arm64" };

fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    format!("{os}-{HERE}")
}

/// A manifest whose program is at `address`.
pub fn shipped(id: &str, version: &str, address: &str, program: &[u8]) -> Value {
    let artifact = json!({ "url": format!("https://{address}"), "sha256": sha256(program) });
    manifest(
        id,
        json!({
            "version": version, "executable": id, "artifacts": { platform(): artifact },
            "provides": { "commands": command(&format!("{id}-tell")) },
        }),
    )
}

/// How far an install went, once it is over.
pub async fn settled(core: &Core, id: &str) -> Value {
    soon("the install ends", async || row(core, id).await.is_some_and(|row| row["status"] != "installing")).await;
    row(core, id).await.unwrap()
}

pub async fn online(folder: &Folder, internet: &Internet, more: Option<(&str, String)>) -> Core {
    let git = ("BOITE_GIT", folder.path().join("git").to_str().unwrap().to_string());
    Core::start_with(folder, [git, ("BOITE_WEB", internet.address.clone())].into_iter().chain(more)).await
}

#[tokio::test]
async fn a_repository_is_shown_then_added_as_it_was_shown() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let first = program(TELLER);
    internet.put("dl.test/tell-1", &*first);
    let file = shipped("tell", "1.0.0", "dl.test/tell-1", &first).to_string();
    let place = published(&folder, "owner/tell", &[("boite-plugin.json", &file)]);
    let core = online(&folder, &internet, None).await;

    let shown = core.ask::<Inspect>(json!({ "url": "example.com/owner/tell/tree/main" })).await;
    let commit = git(&place, &["rev-parse", "HEAD"]);
    assert_eq!((&*shown.source.url, &*shown.source.commit), ("https://example.com/owner/tell", commit.trim()));
    assert_eq!(shown.manifest.as_ref().map(|manifest| &*manifest.version), Some("1.0.0"));
    assert!(internet.asked("dl.test/tell-1").is_empty(), "it is only read");
    // What was published meanwhile is not what was shown.
    published(&folder, "owner/tell", &[("boite-plugin.json", "{}")]);
    core.ask::<Add>(json!({ "previewId": shown.preview_id })).await;
    let added = settled(&core, "tell").await;
    assert_eq!(
        (&added["status"], &added["origin"], &added["version"]),
        (&json!("installed"), &json!("url"), &json!("1.0.0")),
        "{added}"
    );
    assert!(boite(&folder, &["tell-tell"]).unwrap().starts_with("args tell-tell\n"));
    let again = core.refused::<Add>(json!({ "previewId": shown.preview_id })).await.message;
    assert_eq!(again, "plugin preview is unknown or expired; inspect the URL again");

    // A manifest that is wrong says where, and cannot be added.
    let shown = core.ask::<Inspect>(json!({ "url": "https://example.com/owner/tell" })).await;
    let rejected = shown.rejected.expect("it is not one");
    assert_eq!((shown.preview_id, &*rejected.field), (None, "schema"), "{rejected:?}");
    let none = core.refused::<Inspect>(json!({ "url": "https://example.com/owner/none" })).await.message;
    assert!(none.contains("example.com/owner/none"), "{none}");
    let not = core.refused::<Inspect>(json!({ "url": "http://example.com/a/b" })).await.message;
    assert!(not.starts_with("url must be an https URL of a git repository"), "{not}");
    // The interface says these two in the language of whoever reads.
    let away = core.refused::<Inspect>(json!({ "url": "https://git.test/owner/nothing" })).await;
    assert_eq!((away.code, &away.data.unwrap()["reason"]), (api::code::REFUSED, &json!("unreachable")));
    // The id is that of who had it first.
    published(&folder, "thief/tell", &[("boite-plugin.json", &file)]);
    let shown = core.ask::<Inspect>(json!({ "url": "https://example.com/thief/tell" })).await;
    assert_eq!(shown.rejected.unwrap().field, "id");

    // A newer version, and one whose program is not the one it names.
    let two = program("echo two");
    internet.put("dl.test/tell-2", &*two);
    for (digest_of, version, is_good) in [(&b"three"[..], "1.1.0", false), (&two, "1.2.0", true)] {
        let file = shipped("tell", version, "dl.test/tell-2", digest_of).to_string();
        published(&folder, "owner/tell", &[("boite-plugin.json", &file)]);
        let shown = core.ask::<Inspect>(json!({ "url": "https://example.com/owner/tell" })).await;
        assert_eq!(shown.replaces.as_deref(), Some("1.0.0"));
        core.ask::<Add>(json!({ "previewId": shown.preview_id })).await;
        let state = settled(&core, "tell").await;
        let kept = if is_good { "1.2.0" } else { "1.0.0" };
        assert_eq!((&state["version"], state["error"].is_null()), (&json!(kept), is_good), "{state}");
        let said = boite(&folder, &["tell-tell"]).unwrap();
        assert_eq!(said == "two", is_good, "{said}");
    }
    // Windows keeps the files of a program for a moment after it ended.
    #[cfg(windows)]
    {
        use std::{os::windows::fs::OpenOptionsExt, thread, time::Duration};
        let held = folder.data().join("plugins/tell/installed.json");
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(held).unwrap();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(held);
        });
    }
    core.ask::<Uninstall>(json!({ "id": "tell" })).await;
    assert!(row(&core, "tell").await.is_none() && !folder.data().join("plugins/tell").exists());
    core.stop().await;
}

#[tokio::test]
async fn an_install_of_the_list_stops_goes_on_and_is_kept_up_to_date() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let [one, two, three] = ["one", "two", "three"].map(|word| format!("echo {word}\n# {}", "#".repeat(300_000)));
    let [one, two, three] = [one, two, three].map(|text| program(&text));
    internet.stick("dl.test/tell-1", &one, 100_000);
    let mut listed = shipped("tell", "1.0.0", "dl.test/tell-1", &one);
    listed["updates"] = json!({ "repository": "https://example.com/owner/tell", "ref": "main" });
    write(folder.path(), "list.json", json!([listed]).to_string());
    let list = folder.path().join("list.json").to_str().unwrap().to_string();
    let list = ("BOITE_RECOMMENDED", list);
    let mut core = online(&folder, &internet, Some(list.clone())).await;
    let state = row(&core, "tell").await.unwrap();
    assert_eq!((&state["status"], &state["availableVersion"]), (&json!("not-installed"), &json!("1.0.0")));

    // Its source is asked first, which goes on when the install does not.
    let is_looked_at = |plugin: &plugins::Plugin| plugin.updates.as_ref().is_some_and(|updates| updates.checking);
    core.ask::<Install>(json!({ "id": "tell" })).await;
    core.hear::<plugins::Plugin>(is_looked_at).await;
    core.ask::<Cancel>(json!({ "id": "tell" })).await;
    soon("it was looked at", async || row(&core, "tell").await.unwrap()["updates"]["checking"] == false).await;

    core.ask::<Install>(json!({ "id": "tell" })).await;
    core.hear::<plugins::Plugin>(|plugin| plugin.progress > 0.2).await;
    let stopped = core.ask::<Cancel>(json!({ "id": "tell" })).await;
    let state = settled(&core, "tell").await;
    assert_eq!(state["status"], "not-installed", "{stopped:?}");
    internet.put("dl.test/tell-1", one);
    core.ask::<Install>(json!({ "id": "tell" })).await;
    assert_eq!(settled(&core, "tell").await["status"], "installed");
    assert_eq!(boite(&folder, &["tell-tell"]).unwrap(), "one");

    // A version that changes nothing of what it may do comes from its repository.
    internet.put("dl.test/tell-2", &*two);
    let newer = shipped("tell", "1.1.0", "dl.test/tell-2", &two);
    published(&folder, "owner/tell", &[("boite-plugin.json", &newer.to_string())]);
    // A look right after another is the same one, but this core never looked.
    core.stop().await;
    let core = online(&folder, &internet, Some(list.clone())).await;
    core.ask::<CheckUpdates>(json!({ "id": "tell" })).await;
    let state = row(&core, "tell").await.unwrap();
    assert_eq!(state["availableVersion"], "1.1.0", "{state}");
    core.ask::<Install>(json!({ "id": "tell" })).await;
    assert_eq!(settled(&core, "tell").await["version"], "1.1.0");
    assert_eq!(boite(&folder, &["tell-tell"]).unwrap(), "two");

    // What came is not what was said: nothing of it stays, and the one before goes on.
    internet.put("dl.test/tell-3", three);
    let other = shipped("tell", "1.1.5", "dl.test/tell-3", &two);
    published(&folder, "owner/tell", &[("boite-plugin.json", &other.to_string())]);
    core.stop().await;
    let core = online(&folder, &internet, Some(list.clone())).await;
    core.ask::<CheckUpdates>(json!({ "id": "tell" })).await;
    core.ask::<Install>(json!({ "id": "tell" })).await;
    let state = settled(&core, "tell").await;
    assert_eq!((&state["status"], &state["version"]), (&json!("error"), &json!("1.1.0")), "{state}");
    assert!(state["error"].as_str().unwrap().contains("does not match the one its manifest publishes"), "{state}");
    assert_eq!(boite(&folder, &["tell-tell"]).unwrap(), "two");

    // One that asks for more is only told of.
    let mut wider = shipped("tell", "1.2.0", "dl.test/tell-2", &two);
    wider["permissions"] = json!(["threads.read"]);
    published(&folder, "owner/tell", &[("boite-plugin.json", &wider.to_string())]);
    core.stop().await;
    let core = online(&folder, &internet, Some(list)).await;
    core.ask::<CheckUpdates>(json!({ "id": "tell" })).await;
    let state = row(&core, "tell").await.unwrap();
    assert_eq!(state["availableVersion"], "1.1.0", "{state}");
    assert!(state["updates"].to_string().contains("threads.read"), "{state}");
    core.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bun_comes_with_the_first_plugin_that_is_a_script() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let core = online(&folder, &internet, None).await;
    let hello = json!({ "runtime": "bun", "executable": "hello", "provides": { "commands": command("hello-tell") } });
    let path = written(&folder, "hello", hello);
    core.ask::<Dev>(json!({ "path": path })).await;
    let missing = boite(&folder, &["hello-tell"]).unwrap_err();
    assert!(missing.contains("Bun"), "{missing}");
    assert!(core.call::<List>(Empty {}).await.iter().any(|plugin| plugin.id == "hello"));
    core.stop().await;
}

/// The Boite Server app of a phone runs with a Bun of its own, and there is none for a phone to download here.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_script_runs_on_a_phone_with_the_bun_of_its_app() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    bun_at(&folder.path().join("bin/bun"));
    let phone = ("BOITE_ANDROID_SERVER_ROOT", folder.path().to_str().unwrap().into());
    let core = online(&folder, &internet, Some(phone)).await;
    let tell = json!({ "runtime": "bun", "executable": "tell", "provides": { "commands": command("tell-tell") } });
    let path = written(&folder, "tell", tell);
    core.ask::<Dev>(json!({ "path": path })).await;
    assert!(boite(&folder, &["tell-tell"]).unwrap().starts_with("args tell-tell\n"));
    core.stop().await;
}

#[tokio::test]
async fn a_record_that_no_longer_holds_is_shown_and_can_go() {
    let folder = Folder::new();
    let core = start(&folder).await;
    let put = |id: &str, schema: u8, provides: Value| {
        let file = format!("plugins/{id}/{id}{EXE_SUFFIX}");
        write(&folder.data(), &file, "program");
        let platforms = ["linux-x64", "linux-arm64", "darwin-x64", "darwin-arm64", "win32-x64", "win32-arm64"];
        let platforms = platforms.map(|platform| {
            (platform.to_string(), json!({ "url": "https://example.com/it", "sha256": "0".repeat(64) }))
        });
        let manifest = json!({ "schema": schema, "id": id, "name": id, "description": "It.", "version": "1.0.0",
            "homepage": "https://example.com/it", "executable": id,
            "artifacts": Value::from_iter(platforms), "provides": provides });
        let record = json!({ "schema": 1, "origin": "url", "installedAt": 1, "manifest": manifest,
            "source": { "url": "https://example.com/it", "ref": "HEAD", "commit": "c".repeat(40) } });
        write(&folder.data(), &format!("plugins/{id}/installed.json"), record.to_string());
    };
    let pools = |providers: &[&str]| json!({ "accountPools": { "providers": providers } });
    put("old", 0, pools(&["opencode"]));
    put("retired", 1, pools(&["antigravity-cli", "opencode"]));
    put("unknown", 1, pools(&["opencode", "not-an-agent"]));
    // The name of its first command was free when it was installed.
    let commands = ["speech", "tell-all"].map(|name| json!({ "name": name, "description": "It." }));
    put("taken", 2, json!({ "commands": commands, "accountPools": { "providers": ["opencode"] } }));
    let old = row(&core, "old").await.unwrap();
    assert_eq!((&old["status"], &old["rejected"]["field"]), (&json!("rejected"), &json!("manifest.schema")), "{old}");
    assert_eq!(old["rejected"]["expected"], "1 or 2");
    let retired = row(&core, "retired").await.unwrap();
    assert_eq!((&retired["status"], &retired["pools"]), (&json!("installed"), &json!(["opencode"])), "{retired}");
    let taken = row(&core, "taken").await.unwrap();
    assert_eq!((&taken["status"], &taken["pools"]), (&json!("installed"), &json!(["opencode"])), "{taken}");
    assert_eq!(taken["adds"]["commands"], json!(["tell-all"]), "{taken}");
    let unknown = row(&core, "unknown").await.unwrap();
    assert_eq!(unknown["rejected"]["field"], "manifest.provides.accountPools.providers[1]", "{unknown}");

    let refused = core.refused::<Accounts>(json!({ "id": "old" })).await.message;
    assert!(refused.contains("old was refused"), "{refused}");
    let again = core.refused::<Install>(json!({ "id": "old" })).await.message;
    assert!(again.contains("Remove it, then add it again"), "{again}");
    core.ask::<Uninstall>(json!({ "id": "old" })).await;
    assert!(!folder.data().join("plugins/old").exists());
    core.stop().await;
}
