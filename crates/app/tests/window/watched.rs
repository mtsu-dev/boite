//! The pull requests that an agent follows, in the bar of the window.

use super::Core;
use api::pulls::Watch;
use app::App;
use egui::Rect;
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::{env, fs, os::unix::fs::PermissionsExt};

/// Answers every reading with the one there is.
const GH: &str = "#!/bin/sh\ncat \"$(dirname \"$0\")/pull.json\"\n";

/// Longer than the bar is wide.
const TITLE: &str = "Follow each of the two hundred bikes of the station through every street of the old town and back to \
                     the depot, then count them, clean them and put them where they belong before the morning";

#[test]
fn the_pull_requests_of_a_conversation_stand_beside_the_button_of_the_panel() {
    let core = Core::among("watched", 15, |folder| {
        let bin = folder.join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("gh"), GH).unwrap();
        fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
        let run =
            json!({ "name": "test", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://x/run" });
        let checks = json!({ "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } });
        let pull = json!({
            "number": 7, "url": "https://github.com/o/r/pull/7", "title": "Count the bikes", "state": "OPEN",
            "isDraft": false, "headRefName": "work", "baseRefName": "main", "isCrossRepository": false,
            "headRepository": { "nameWithOwner": "o/r" }, "headRefOid": "aaaaaaaaaaaa", "mergeable": "MERGEABLE",
            "mergeStateStatus": "CLEAN", "updatedAt": "2026-12-01T10:00:00Z", "body": "",
            "count": { "totalCount": 0 }, "commits": { "nodes": [{ "commit": checks }] },
        });
        let found = json!({ "data": { "viewer": { "login": "ada" }, "repository": { "pullRequest": pull } } });
        fs::write(bin.join("pull.json"), found.to_string()).unwrap();
        vec![("PATH", format!("{}:{}", bin.display(), env::var("PATH").unwrap_or_default()))]
    });
    let Some(core) = core else { return };
    let thread = core.conversation(TITLE, "It is open");
    core.call::<Watch>(json!({ "threadId": thread, "url": "https://github.com/o/r/pull/7" }));
    let mut window = core.window();
    window.click(TITLE);
    window.see("Pull request watches: #7");
    let apart = |window: &Harness<App>| {
        let chip = window.get_by_label_contains("Pull request watches: #7").rect();
        window.get_by_label("Panel").rect().left() - chip.right()
    };
    let closed = apart(&window.harness);
    assert!((0.0..=20.0).contains(&closed), "{closed}");
    // A panel takes the half of the page, and they stay at the right of the window.
    window.click("Panel");
    window.see("Open a panel");
    for _ in 0..10 {
        window.harness.step();
    }
    assert_eq!(apart(&window.harness), closed);
    // The title stops before them.
    let chip = window.harness.get_by_label_contains("Pull request watches: #7").rect();
    let titles = window.harness.query_all_by_label_contains(TITLE).map(|title| title.rect());
    let in_the_bar: Vec<_> = titles.filter(|title| title.bottom() < 40.0 && title.left() > 300.0).collect();
    let fits = |title: &Rect| title.width() > 0.0 && title.right() <= chip.left();
    assert!(!in_the_bar.is_empty() && in_the_bar.iter().all(fits), "{in_the_bar:?}");
}
