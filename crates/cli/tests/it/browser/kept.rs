//! What a browser leaves behind: recipes of an agent, videos of a tab, half a download. And what a machine without one
//! says.

use super::{Typed, pages::serve, start, start_with};
use crate::core::{Core, Folder, PATIENCE, soon};
use api::{browser::Status, threads::ThreadParams};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::time::timeout;

const STOCK: &str = "await page.open(args[0] + '/' + args[1])\nconst said = await page.get('text', 'h1')\n\
                     if (said !== 'Second') throw new Error('no stock line: ' + said)\nreturn said";

#[tokio::test]
async fn a_recipe_is_kept_once_it_has_worked() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let recipe = async |words: &[&str], script: &str| typed.run(&[&["recipe"], words].concat(), script).await;
    let save = ["save", "stock", "-", "--about", "Whether an item is in stock", "--usage", "<site> <item>"];
    let none = "no recipe on this machine yet";
    assert!(recipe(&["list"], "").await.unwrap().contains(none));
    let refused = recipe(&["save", "stock", "-", "hat"], STOCK).await.unwrap_err();
    assert!(refused.contains("needs --about"), "{refused}");
    let refused = recipe(&["save", "Stock", "-", "--about", "x"], STOCK).await.unwrap_err();
    assert!(refused.contains("a recipe name is 1 to 48 lowercase letters"), "{refused}");

    // One that fails its own run is not kept.
    let failed = recipe(&[&save[..], &[&site, "form"]].concat(), STOCK).await.unwrap_err();
    assert!(failed.contains("recipe stock not saved: its run stopped at stock.js line 3"), "{failed}");
    assert!(recipe(&["list"], "").await.unwrap().contains(none));

    recipe(&[&save[..], &[&site, "second"]].concat(), STOCK).await.unwrap();
    let listed = recipe(&["list"], "").await.unwrap();
    let about = "stock  Whether an item is in stock\n  boite browser recipe run stock <site> <item>\n  127.0.0.1";
    assert!(listed.starts_with(about) && listed.contains("; 1 run, last passed "), "{listed}");

    // The site changed: the run names its step, shows the page, and says how to repair the recipe.
    let broken = recipe(&["run", "stock", &site, "form"], "").await.unwrap_err();
    let page = format!("✗ stock.js line 3: no stock line: Sign up\npage now: Form  {site}/form\n");
    assert!(broken.contains(&page) && broken.contains("recipe stock needs a repair"), "{broken}");
    let listed = recipe(&["list"], "").await.unwrap();
    assert!(listed.contains(": stock.js line 3: no stock line: Sign up; repair it before relying on it"), "{listed}");

    // Who repairs it need not repeat what it does.
    let repaired = STOCK.replace("said !== 'Second'", "!['Second', 'Sign up'].includes(said)");
    recipe(&["save", "stock", "-", &site, "form"], &repaired).await.unwrap();
    let shown = recipe(&["show", "stock"], "").await.unwrap();
    assert!(
        shown.starts_with(about) && shown.contains("; 3 runs, last passed ") && shown.ends_with(&repaired),
        "{shown}"
    );
    assert!(recipe(&["run", "stock", &site, "form"], "").await.unwrap().ends_with("Sign up"));
    assert!(recipe(&["delete", "stock"], "").await.unwrap().contains("✓ Deleted recipe stock"));
    let gone = recipe(&["run", "stock"], "").await.unwrap_err();
    assert!(gone.contains("no recipe stock on this machine"), "{gone}");
    core.stop().await;
}

#[tokio::test]
async fn a_download_that_was_refused_takes_no_room() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    typed.say(&["open", "-q", &format!("{}/files", serve())]).await;
    let huge = typed.downloads("Huge").await;
    let refused = typed.run(&["download", "wait", &huge], "").await;
    let refused = refused.unwrap_or_else(|error| error);
    assert!(refused.contains("larger than 1 GiB"), "{refused}");
    typed.say(&["click", "-q", "text=Notes"]).await;
    let has_notes = async || typed.say(&["downloads"]).await.contains("done  21 B  notes.txt");
    soon("the next one is kept", has_notes).await;
    core.stop().await;
}

#[tokio::test]
async fn a_video_of_a_tab_is_saved_where_the_agent_works() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    typed.say(&["open", "-q", &format!("{site}/form")]).await;
    let none = typed.run(&["recording-stop"], "").await.unwrap_err();
    assert!(none.contains("no browser recording has started in this tab"), "{none}");
    typed.say(&["recording-start"]).await;
    let twice = typed.run(&["recording-start"], "").await.unwrap_err();
    assert!(twice.contains("a browser recording is already running in this tab"), "{twice}");
    typed.say(&["fill", "-q", "#name", "Ada"]).await;
    typed.say(&["scroll", "-q", "down"]).await;
    typed.say(&["wait", "600"]).await;
    let stopped = async || {
        let saved: Value = serde_json::from_str(&typed.say(&["recording-stop", "--json"]).await).unwrap();
        let path = std::path::PathBuf::from(saved["path"].as_str().unwrap());
        let video = std::fs::read(&path).unwrap();
        // A Chromium without the codecs of a licence gives the other kind.
        let is = if path.extension().unwrap() == "mp4" {
            video.get(4..8) == Some(b"ftyp")
        } else {
            video.starts_with(b"\x1a\x45\xdf\xa3")
        };
        assert!(is && video.len() as u64 == saved["bytes"], "{saved}");
        assert_eq!(host::real(path.parent().unwrap()).unwrap(), host::real(folder.path()).unwrap());
    };
    stopped().await;
    // The core keeps nothing of it.
    let again = typed.run(&["recording-stop"], "").await.unwrap_err();
    assert!(again.contains("no browser recording has started in this tab"), "{again}");
    // One that is stopped before its encoder gave anything has a picture too.
    typed.say(&["recording-start"]).await;
    stopped().await;
    core.stop().await;
}

#[tokio::test]
async fn a_video_that_a_person_began_outlives_the_turn_of_an_agent() {
    let folder = Folder::new();
    let Some(mut core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    typed.say(&["open", "-q", &format!("{site}/form")]).await;
    typed.say(&["recording-start"]).await;
    core.turn(typed.thread, "/run boite browser get title").await;
    typed.say(&["recording-stop"]).await;
    // That of the agent goes with it.
    core.turn(typed.thread, "/run boite browser recording-start").await;
    let gone = typed.run(&["recording-stop"], "").await.unwrap_err();
    assert!(gone.contains("the recording was discarded because the agent's turn ended"), "{gone}");
    core.stop().await;
}

#[tokio::test]
async fn a_tab_behind_another_one_is_pictured_as_soon() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let (site, typed) = (serve(), Typed { folder: &folder, thread: core.thread(&folder).await.id });
    let mut tabs = vec![];
    for page in ["form", "second"] {
        typed.say(&["tab", "new", &format!("{site}/{page}")]).await;
        let status = core.call::<Status>(ThreadParams { thread_id: typed.thread }).await;
        tabs.extend(status.tabs.into_iter().find(|tab| tab.active).map(|tab| tab.tab_id));
    }
    let began = Instant::now();
    for (shot, tab) in tabs.iter().cycle().take(6).enumerate() {
        typed.say(&["screenshot", &format!("{shot}.png"), "--tab", tab]).await;
    }
    typed.say(&["recording-start", "--tab", &tabs[0]]).await;
    typed.say(&["wait", "600", "--tab", &tabs[0]]).await;
    typed.say(&["recording-stop", "--tab", &tabs[0]]).await;
    // One that waits takes 30 s.
    assert!(began.elapsed() < Duration::from_secs(25), "{:?}", began.elapsed());
    core.stop().await;
}

#[tokio::test]
async fn a_machine_without_a_browser_says_so() {
    let folder = Folder::new();
    let core = Core::start_with(&folder, vec![("BOITE_BROWSER", "/nonexistent/chrome".to_string())]).await;
    let thread_id = core.thread(&folder).await.id;
    let status = core.call::<Status>(ThreadParams { thread_id }).await;
    assert!(!status.available && status.reason.is_some_and(|reason| reason.contains("/nonexistent/chrome")));
    let typed = Typed { folder: &folder, thread: thread_id };
    let refused = typed.run(&["open", "http://127.0.0.1:9/"], "").await.unwrap_err();
    assert!(refused.contains("the agent browser cannot start on "), "{refused}");
    core.stop().await;
}

/// A machine with a graphics card draws each point of a page with four. Here any does.
#[cfg(unix)]
#[tokio::test]
async fn a_screenshot_of_a_sharp_screen_is_as_large_as_the_page_and_true() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let Some(chrome) = ::host::locate("chrome-headless-shell").or_else(|| ::browser::find().ok()) else {
        return println!("skipped: no Chrome on this machine");
    };
    let sharp = folder.path().join("sharp");
    let script = format!("#!/bin/sh\nexec '{}' \"$@\" --force-device-scale-factor=2\n", chrome.display());
    std::fs::write(&sharp, script).unwrap();
    std::fs::set_permissions(&sharp, std::fs::Permissions::from_mode(0o755)).unwrap();
    let Some(core) = start_with(&folder, [("BOITE_BROWSER", sharp.display().to_string())]).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    typed.say(&["open", "-q", &format!("{}/glass", serve())]).await;
    typed.say(&["resize", "300", "240"]).await;
    typed.say(&["screenshot", "page.png"]).await;
    let taken = BASE64_STANDARD.encode(std::fs::read(folder.path().join("page.png")).unwrap());
    let read = format!(
        "fetch('data:image/png;base64,{taken}').then(taken => taken.blob()).then(createImageBitmap).then(taken => {{
           const context = new OffscreenCanvas(taken.width, taken.height).getContext('2d');
           context.drawImage(taken, 0, 0);
           const [red, green] = context.getImageData(130, 130, 1, 1).data;
           return [devicePixelRatio, taken.width, taken.height, red < 50, green > 200].join();
         }})"
    );
    assert_eq!(typed.say(&["eval", &read]).await, "2,300,240,true,true");
    core.stop().await;
}

/// Chrome asks whether to leave a download, on macOS in a window of its own.
#[tokio::test]
async fn it_ends_by_itself_with_a_download_under_way() {
    let folder = Folder::new();
    // The one of a person asks. One made for tests never does.
    let Some(program) = ::browser::find().ok().or_else(|| ::host::locate("chrome-headless-shell")) else {
        return println!("skipped: no Chrome on this machine");
    };
    let (told, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let profile = folder.path().join("profile");
    let chrome = ::browser::Chrome::start(&program, &profile, folder.path(), |agent| agent, told).await.unwrap();
    let tab = chrome.open().await.unwrap();
    tab.go(&format!("{}/second", serve())).await.unwrap();
    tab.evaluate::<String>("location.href = '/endless'").await.unwrap();
    let begun = async {
        while !matches!(heard.recv().await, Some(::browser::Told::Moved(progress)) if progress.state == "inProgress") {}
    };
    timeout(PATIENCE, begun).await.expect("the download begins");
    let asked = Instant::now();
    chrome.end().await;
    // It is killed after that long.
    assert!(asked.elapsed() < Duration::from_secs(5), "{:?}", asked.elapsed());
    let mut last = String::new();
    while let Ok(told) = heard.try_recv() {
        if let ::browser::Told::Moved(progress) = told {
            last = progress.state;
        }
    }
    assert_eq!(last, "canceled");
}
