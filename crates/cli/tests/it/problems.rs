//! The problems that Settings > Diagnostics tells in the words of its reader: it knows them by their names in the log.

use crate::{
    core::{Core, Folder, script},
    providers::describe,
    workspace::fetch,
};
use api::{
    git::Status,
    logs::{ExportFile, NoChoice, Summarize, SummaryParams},
};
use serde_json::json;
use std::fs;

/// Each kind there is, and the agent of its last line when that names one.
pub async fn problems(core: &Core) -> Vec<(String, Option<String>)> {
    let summary = core.call::<Summarize>(SummaryParams::default()).await;
    summary.problems.into_iter().map(|it| (format!("{}/{}", it.source, it.event), it.provider_id)).collect()
}

fn holds(problems: &[(String, Option<String>)], name: &str, provider: Option<&str>) {
    assert!(problems.contains(&(name.into(), provider.map(String::from))), "{name} is not in {problems:?}");
}

#[tokio::test]
async fn what_fails_here_has_the_name_the_page_knows() {
    let folder = Folder::new();
    script(&folder.path().join("bin/git"), "echo 'fatal: bad object HEAD' >&2; exit 128");
    describe(&folder, "odd", json!([]), json!({ "protocol": "nobody" }));
    let silent = script(&folder.path().join("silent"), "exit 1");
    // It is there, and what would run it is not.
    fs::write(&silent, "#!/nowhere/at/all\n").unwrap();
    describe(&folder, "silent", json!([{ "kind": "file", "value": silent }]), json!({ "protocol": "claude-sdk" }));
    let mut core = Core::start(&folder).await;
    let mute = core.thread_with(&folder, "silent").await.id;
    core.turn(mute, "hello").await;
    let thread = core.thread(&folder).await.id;
    core.refused::<Status>(json!({ "threadId": thread })).await;

    let found = problems(&core).await;
    for name in ["git/git.failed", "providers/provider.rejected", "silent/driver.process.spawn-failed"] {
        holds(&found, name, None);
    }
    core.stop().await;
}

/// As when the disk is full, which is when one wants it most.
#[tokio::test]
async fn a_report_that_cannot_be_kept_is_still_handed_over() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    fs::write(folder.data().join("logs/exports"), "in the way").unwrap();
    let report = core.call::<ExportFile>(NoChoice {}).await;
    let (status, text) = fetch(&core.url, &report.url, "");
    assert!(status == "200" && text.contains("Boite diagnostics") && report.name.ends_with(".txt"), "{status} {text}");
    fs::remove_file(std::env::temp_dir().join(&report.name)).unwrap();
    core.stop().await;
}
