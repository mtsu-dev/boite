//! What a person allows for good.

use crate::core::{Core, Folder};
use api::{
    ThreadId,
    messages::Decision,
    permissions::{Answer, AnswerParams, List, Permission, Requested, Scope},
    threads::{AboutParams, Archive},
    turns::Turn,
};
use serde_json::json;
use std::fs;

/// Reads files, all at once, and gives the cards that this raises.
async fn read(core: &mut Core, thread: ThreadId, paths: &str, cards: usize) -> (Turn, Vec<Permission>) {
    let turn = core.prompt(thread, &format!("[permission-file:{paths}]")).await;
    let mut asked = vec![];
    for _ in 0..cards {
        asked.push(core.hear::<Requested>(|_| true).await.0);
    }
    (turn, asked)
}

fn given(asked: &Permission, decision: Decision, scope: Option<Scope>) -> AnswerParams {
    AnswerParams { request_id: asked.id, decision, always: scope.is_some(), scope }
}

/// A file that needs no card. One would hold the turn.
async fn passes(core: &mut Core, thread: ThreadId, path: &str) {
    let (turn, _) = read(core, thread, path, 0).await;
    core.done(turn.id).await;
}

async fn asks(core: &mut Core, thread: ThreadId, path: &str) {
    let (turn, asked) = read(core, thread, path, 1).await;
    core.call::<Answer>(given(&asked[0], Decision::Deny, None)).await;
    core.done(turn.id).await;
}

#[tokio::test]
async fn a_folder_is_allowed_for_good_until_the_mode_changes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let place = folder.path().join("project").canonicalize().unwrap();
    for name in ["reports/real", "reportsbis", "private/deep"] {
        fs::create_dir_all(place.join(name)).unwrap();
    }
    // All three wait, and the answer to one covers those that are inside.
    let (turn, asked) = read(&mut core, thread, "reports/a.pdf|reports/q4/b.pdf|private/c.pdf", 3).await;
    assert_eq!(
        asked[0].folder.as_deref(),
        Some(&*place.join("reports").to_string_lossy()).map(|path| path.trim_start_matches(r"\\?\"))
    );
    core.call::<Answer>(given(&asked[0], Decision::Allow, Some(Scope::Folder))).await;
    let waiting = core.call::<List>(AboutParams { thread_id: Some(thread) }).await;
    assert_eq!(waiting.iter().map(|asked| asked.id).collect::<Vec<_>>(), [asked[2].id]);
    core.call::<Answer>(given(&asked[2], Decision::Deny, None)).await;
    core.done(turn.id).await;

    for path in ["reports/b.pdf", "reports/new/sub/c.pdf", "reports/real/../d.pdf"] {
        passes(&mut core, thread, path).await;
    }
    for path in ["private/d.pdf", "reportsbis/e.pdf", "reports/../private/f.pdf", "reports/gone/../g.pdf"] {
        asks(&mut core, thread, path).await;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        for (link, target) in [("elsewhere", "private"), ("deep", "private/deep"), ("dangling", "private/gone")] {
            symlink(place.join(target), place.join("reports").join(link)).unwrap();
        }
        for path in ["elsewhere/a.pdf", "elsewhere/new/a.pdf", "deep/../a.pdf", "dangling/a.pdf", "dangling"] {
            asks(&mut core, thread, &format!("reports/{path}")).await;
        }
        fs::rename(place.join("reports"), place.join("moved")).unwrap();
        symlink(place.join("private"), place.join("reports")).unwrap();
        asks(&mut core, thread, "reports/b.pdf").await;
        fs::remove_file(place.join("reports")).unwrap();
        fs::rename(place.join("moved"), place.join("reports")).unwrap();
    }
    passes(&mut core, thread, "reports/b.pdf").await;
    for mode in ["acceptEdits", "default"] {
        core.change(thread, json!({ "permissionMode": mode })).await;
    }
    asks(&mut core, thread, "reports/b.pdf").await;
    core.stop().await;
}

#[tokio::test]
async fn a_folder_is_not_offered_everywhere() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let (turn, asked) = read(&mut core, thread, "/report.pdf", 1).await;
    let asked = &asked[0];
    assert_eq!(asked.folder, None);
    let answer = |always, decision, scope| json!({ "requestId": asked.id, "decision": decision, "always": always, "scope": scope });
    let told = core.refused::<Answer>(answer(true, "allow", "folder")).await.message;
    assert!(told.contains("has no folder field"), "{told}");
    let told = core.refused::<Answer>(answer(true, "deny", "call")).await.message;
    assert_eq!(told, "always goes with allow: a deny is never remembered");
    core.call::<Answer>(given(asked, Decision::Allow, Some(Scope::Call))).await;
    core.done(turn.id).await;
    passes(&mut core, thread, "/report.pdf").await;
    asks(&mut core, thread, "/other.pdf").await;
    // It ends with the conversation being put away, and with Boite.
    for archived in [true, false] {
        core.ask::<Archive>(json!({ "threadId": thread, "archived": archived })).await;
    }
    let (turn, asked) = read(&mut core, thread, "/report.pdf", 1).await;
    core.call::<Answer>(given(&asked[0], Decision::Allow, Some(Scope::Call))).await;
    core.done(turn.id).await;
    passes(&mut core, thread, "/report.pdf").await;
    core.stop().await;
    let mut core = Core::start(&folder).await;
    core.subscribe(thread).await;
    asks(&mut core, thread, "/report.pdf").await;
    core.stop().await;
}
