//! The desktop of a conversation where it is a part of the session of the person: a hidden one on Windows, and on macOS
//! apps that open behind what they do.
#![cfg(any(windows, target_os = "macos"))]

use crate::core::{Core, Folder, holds, runs, soon};
use api::{
    code,
    desktop::{Kind, Run, Start, Status, Stop},
};
use serde_json::{Value, json};
use std::fs;

/// A program with a window that every such machine has, how this one is asked to say 3, and what refuses to start.
#[cfg(windows)]
const PROGRAM: (&str, Kind, [&str; 3], &str) =
    ("charmap", Kind::Windows, ["cmd", "/c", "echo here& exit 3"], "explorer");
#[cfg(target_os = "macos")]
const PROGRAM: (&str, Kind, [&str; 3], &str) = ("Calculator", Kind::Macos, ["sh", "-c", "echo here; exit 3"], "open");

#[tokio::test]
async fn a_program_opens_where_it_takes_nothing_from_the_person_and_ends_with_the_desktop() {
    let (name, kind, ends, refused) = PROGRAM;
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let run = |command: &[&str]| json!({ "threadId": thread.id, "command": command, "cwd": thread.cwd });
    let its = json!({ "threadId": thread.id });
    let sized = core.refused::<Start>(json!({ "threadId": thread.id, "width": 640, "height": 480 })).await;
    assert_eq!((sized.code, sized.message.contains("a size is for a Linux desktop")), (code::INVALID_PARAMS, true));

    let ran = core.ask::<Run>(run(&[name])).await;
    let said = fs::read_to_string(&ran.app.log).unwrap();
    assert_eq!((ran.app.exit_code, ran.session.kind), (None, kind), "{said}");
    assert!(runs(ran.app.pid));
    let is_shown = || {
        let all = host::windows::list().unwrap();
        all.iter().any(|window| window.path.to_lowercase().contains(&name.to_lowercase()))
    };
    match kind {
        Kind::Windows => {
            assert!(ran.session.display.starts_with("boite-") && ran.session.width > 0, "{}", ran.session.display);
            assert!(!is_shown(), "no screen shows it");
        }
        _ => {
            assert_eq!((ran.session.display.as_str(), ran.session.width), ("background", 0));
            soon("its window is there", async || is_shown()).await;
        }
    }

    // One that ends at once says how, and what it wrote is kept.
    let ended = core.ask::<Run>(run(&ends)).await.app;
    assert_eq!(ended.exit_code, Some(3));
    holds(&fs::read_to_string(&ended.log).unwrap(), &["here"]);
    let why = match core.attempt::<Run>(run(&[refused])).await {
        Ok(ran) => fs::read_to_string(&ran.app.log).unwrap(),
        Err(problem) => problem.message,
    };
    assert!(
        why.contains("opens its windows in that of the user") || why.contains("Boite does not follow them"),
        "{why}"
    );

    core.crash().await;
    let core = Core::start(&folder).await;
    let again = core.ask::<Status>(its.clone()).await.session.expect("it outlives the core");
    let pids: Vec<_> = again.apps.iter().filter(|app| app.exit_code.is_none()).map(|app| app.pid).collect();
    assert_eq!((again.display, pids.contains(&ran.app.pid)), (ran.session.display, true));
    assert!(core.ask::<Stop>(its.clone()).await.stopped);
    soon("it ends with the desktop", async || !runs(ran.app.pid)).await;
    let is_none = |status: Value| status["session"].is_null();
    assert!(is_none(serde_json::to_value(core.ask::<Status>(its).await).unwrap()));
    core.stop().await;
}
