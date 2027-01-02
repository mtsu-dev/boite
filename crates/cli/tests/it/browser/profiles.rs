//! Who a browser is for a site: the profile of its tabs and the passkeys it signs in with.

use super::{Typed, pages::serve, start};
use crate::core::{Folder, soon};
use api::{
    browser::{Command as Act, Status},
    settings,
};
use serde_json::json;

#[tokio::test]
async fn a_tab_opens_in_the_profile_it_names() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let work = |agent| json!({ "browserProfiles": [{ "id": "p-work", "name": "Work", "userAgent": agent }] });
    let wrong = [
        json!({ "mode": "other", "value": "ok" }),
        json!({ "mode": "suffix", "value": "x\r\nX-Injected: yes" }),
        json!({ "mode": "suffix", "value": "mozilla/5.0 (X11) Chrome/158.0.0.0" }),
    ];
    for agent in wrong {
        core.refused::<settings::Set>(work(agent)).await;
    }
    core.refused::<settings::Set>(json!({ "browserProfiles": [{ "id": "p-1", "name": "Private" }] })).await;
    core.refused::<settings::Set>(json!({ "browserDefaultProfile": "private" })).await;
    core.ask::<settings::Set>(work(json!({ "mode": "suffix", "value": " Bounty/1 " }))).await;

    let listed = typed.say(&["profiles"]).await;
    assert!(listed.contains("Work") && listed.contains("p-work"), "{listed}");
    let (page, agent) = (format!("{site}/second"), ["eval", "navigator.userAgent"]);
    typed.say(&["open", "-q", &page]).await;
    typed.say(&["eval", "document.cookie = 'who=Ada'"]).await;
    assert!(!typed.say(&agent).await.contains("Bounty"));
    // One of another profile knows nothing of it, and one that keeps nothing neither.
    for profile in ["WORK", "private"] {
        typed.say(&["open", "-q", &page, "--profile", profile]).await;
        assert_eq!(typed.say(&["eval", "document.cookie"]).await, "", "{profile}");
        assert_eq!(typed.say(&agent).await.ends_with(" Bounty/1"), profile == "WORK");
    }
    let unknown = typed.run(&["open", &page, "--profile", "Nobody"], "").await.unwrap_err();
    assert!(unknown.contains("no browser profile is named Nobody; browser profiles lists them"), "{unknown}");

    // An agent adds one for a second account, once for each name.
    typed.say(&["profiles", "add", "Second", "account"]).await;
    let again = typed.say(&["profiles", "add", "second account"]).await;
    assert!(again.contains("Already listed: browser profile Second account (p-"), "{again}");
    core.stop().await;
}

/// A sign-in that is not kept on the disk is one until the browser ends, though no tab of it is open any more.
#[tokio::test]
async fn a_sign_in_stays_when_the_last_tab_leaves_its_profile() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, thread) = (serve(), core.thread(&folder).await.id);
    let typed = Typed { folder: &folder, thread };
    let work = json!({ "browserProfiles": [{ "id": "p-work", "name": "Work" }] });
    core.ask::<settings::Set>(work).await;
    typed.say(&["open", "-q", &format!("{site}/second")]).await;
    let signed_in = async || typed.say(&["eval", "document.cookie"]).await;
    typed.say(&["eval", "document.cookie = 'who=Ada'"]).await;
    for (profile, cookie) in [("Work", ""), ("default", "who=Ada")] {
        let tabs = async || core.ask::<Status>(json!({ "threadId": thread })).await.tabs;
        soon("the page is there", async || tabs().await.iter().any(|tab| tab.title == "Second")).await;
        let moves = json!({ "threadId": thread, "action": { "kind": "profile-switch", "profile": profile } });
        let moved = core.ask::<Act>(moves).await;
        assert_eq!(moved.title.as_deref(), Some("Second"));
        assert_eq!(signed_in().await, cookie, "{profile}");
    }
    typed.say(&["close"]).await;
    typed.say(&["open", "-q", &format!("{site}/second")]).await;
    assert_eq!(signed_in().await, "who=Ada");
    core.stop().await;
}

/// Who goes back to an older Boite finds its sign-ins again in the newer one.
#[tokio::test]
async fn the_sign_ins_of_a_profile_that_does_not_read_stay() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    core.ask::<settings::Set>(json!({ "browserProfiles": [{ "id": "p-work", "name": "Work" }] })).await;
    core.stop().await;
    let of_tomorrow = json!({ "id": "p-later", "name": "Later", "engine": "of-tomorrow" });
    let sql = "UPDATE documents SET data = json_insert(data, '$.browserProfiles[#]', json(?1)) WHERE id = 'settings'";
    assert_eq!(folder.journal().execute(sql, [of_tomorrow.to_string()]).unwrap(), 1);
    let [work, later, gone] = ["p-work", "p-later", "p-gone"].map(|id| folder.data().join("browser").join(id));
    for kept in [&work, &later, &gone] {
        std::fs::create_dir_all(kept.join("inside")).unwrap();
    }

    let core = start(&folder).await.unwrap();
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let listed = typed.say(&["profiles"]).await;
    assert!(listed.contains("p-work") && !listed.contains("p-later"), "{listed}");
    typed.say(&["open", "-q", &format!("{}/second", serve())]).await;
    soon("the folder of no profile is gone", async || !gone.exists()).await;
    // The list is written again by one that was never told of it.
    std::fs::create_dir_all(&gone).unwrap();
    typed.say(&["profiles", "add", "Second"]).await;
    soon("the folder of no profile is gone again", async || !gone.exists()).await;
    let twice = typed.run(&["profiles", "add", "Later"], "").await.unwrap_err();
    assert!(twice.contains("a list without Later, which a newer Boite wrote"), "{twice}");
    core.stop().await;
    assert!(work.exists() && later.exists());
    let sql = "SELECT data ->> '$.browserProfiles[2].engine' FROM documents WHERE id = 'settings'";
    assert_eq!(folder.journal().query_row(sql, [], |row| row.get::<_, String>(0)).unwrap(), "of-tomorrow");
}

#[tokio::test]
async fn a_private_sign_in_ends_with_the_last_private_tab() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let left = folder.data().join("browser/private-01234567-89ab-cdef-0123-456789abcdef");
    std::fs::create_dir_all(&left).unwrap();
    let open = ["open", "-q", &format!("{}/second", serve()), "--profile", "private"];
    let cookie = ["eval", "document.cookie"];
    typed.say(&open).await;
    soon("what an earlier core left is gone", async || !left.exists()).await;
    typed.say(&["eval", "document.cookie = 'who=Ada'"]).await;
    typed.say(&open).await;
    typed.say(&["close"]).await;
    assert_eq!(typed.say(&cookie).await, "who=Ada", "another private tab is open");
    typed.say(&["close"]).await;
    typed.say(&open).await;
    assert_eq!(typed.say(&cookie).await, "");
    typed.say(&["close"]).await;
    let kept = folder.data().join("browser/private");
    soon("nothing of it stays on the disk", async || !kept.exists()).await;
    core.stop().await;
}

/// The next one would find its sign-ins.
#[tokio::test]
async fn a_private_tab_never_opens_on_what_another_left() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let left = folder.data().join("browser/private/left");
    std::fs::create_dir_all(left.join("inside")).unwrap();
    let open = ["open", "-q", &format!("{}/second", serve()), "--profile", "private"];
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().write(true).create_new(true).share_mode(0).open(left.join("held")).unwrap();
        let refused = typed.run(&open, "").await.unwrap_err();
        assert!(refused.contains("while what the last one left cannot be removed"), "{refused}");
        drop(held);
    }
    #[cfg(unix)]
    std::fs::set_permissions(&left, std::os::unix::fs::PermissionsExt::from_mode(0o0)).unwrap();
    typed.say(&open).await;
    assert!(!left.exists());
    core.stop().await;
}

#[tokio::test]
async fn a_passkey_is_made_used_and_refused() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let door = serve().replace("127.0.0.1", "localhost") + "/door";
    typed.say(&["open", "-q", &door]).await;
    let waits = async |button: &str, what: &str| {
        let clicked = typed.say(&["click", &format!("text={button}")]).await;
        assert!(clicked.contains(&format!("boite browser passkey {what} pk-")), "{clicked}");
        let told = typed.say(&["passkey"]).await;
        let id = told.split_whitespace().find(|word| word.starts_with("pk-"));
        id.unwrap_or_else(|| panic!("{told}")).to_string()
    };
    let said = || typed.say(&["get", "text", "#said"]);

    let id = waits("Register", "create").await;
    let made = typed.say(&["passkey", "create", &id, "made.json"]).await;
    let kept = std::fs::read_to_string(folder.path().join("made.json")).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    let key = kept["keyValue"].as_str().unwrap();
    assert!(made.starts_with("✓ The site registered passkey ") && !made.contains(key), "{made}");
    let account = said().await;
    // What was written is never written over.
    let id = waits("Register", "create").await;
    typed.run(&["passkey", "create", &id, "made.json"], "").await.unwrap_err();
    typed.say(&["passkey", "cancel", &id]).await;
    assert_eq!(said().await, "NotAllowedError");

    let id = waits("Sign in", "use").await;
    let signed = typed.say(&["passkey", "use", &id, "made.json"]).await;
    assert!(signed.starts_with("✓ Signed in to http://localhost") || signed.starts_with("✓ Signed in to localhost"));
    assert_eq!(said().await, account);
    let gone = typed.run(&["passkey", "cancel", &id], "").await.unwrap_err();
    assert!(gone.contains(&format!("no passkey request {id} waits in this conversation")), "{gone}");
    core.stop().await;
}

/// The browser of private tabs ends with the last one, but not under one that opens.
#[tokio::test]
async fn a_private_tab_opens_while_the_last_one_closes() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let mut closes = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let mut opens = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let open = ["open", "-q", &format!("{}/second", serve()), "--profile", "private"];
    closes.say(&open).await;
    for _ in 0..6 {
        tokio::join!(closes.say(&["close"]), opens.say(&open));
        assert_eq!(opens.say(&["get", "title"]).await, "Second");
        std::mem::swap(&mut closes, &mut opens);
    }
    core.stop().await;
}
