//! What a target names beyond the document of the page, and a page that answers nobody.

use super::{Typed, pages::serve, start};
use crate::core::Folder;

/// A selector and a text find what a person sees, whichever document has it, as the refs of a snapshot do.
#[tokio::test]
async fn a_target_is_found_in_the_frames_of_a_page() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    typed.say(&["open", "-q", &format!("{}/framed", serve())]).await;

    // A frame of another site, in a process of its own.
    typed.say(&["wait", "[oninput]"]).await;
    typed.say(&["wait", "--text", "Code"]).await;
    typed.say(&["fill", "-q", "[oninput]", "1234"]).await;
    assert_eq!(typed.say(&["get", "text", "label:has([oninput]) + p"]).await, "Typed 1234");
    typed.say(&["click", "-q", "text=Typed 1234"]).await;
    // One of the same site.
    typed.say(&["fill", "-q", "#name", "Ada"]).await;
    typed.say(&["click", "-q", "text=Save"]).await;
    typed.say(&["wait", "--text", "Saved Ada"]).await;
    assert_eq!(typed.say(&["get", "text", "h1 ~ #said"]).await, "Saved Ada");
    // What the page has itself comes first.
    assert_eq!(typed.say(&["get", "text", "h1"]).await, "Shop");
    for (target, count) in [("h1", "1"), ("label", "2"), ("[oninput]", "1"), ("#none", "0")] {
        assert_eq!(typed.say(&["get", "count", target]).await, count, "{target}");
    }

    let missing = typed.run(&["click", "#none"], "").await.unwrap_err();
    assert!(missing.contains("selector must match exactly one element; matched 0"), "{missing}");
    let missing = typed.run(&["wait", "#none", "--timeout", "600"], "").await.unwrap_err();
    assert!(missing.contains("wait timed out after 600 ms"), "{missing}");
    core.stop().await;
}

/// It would not answer before somebody closes it.
#[tokio::test]
async fn a_page_that_its_own_script_holds_answers_again() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let site = serve();
    typed.say(&["open", "-q", &format!("{site}/hangs")]).await;
    typed.say(&["click", "-q", "text=Begin"]).await;
    // Not a `wait` of the page: it waits for the script as well, longer on a slow machine than the script lasts.
    let begins = std::time::Duration::from_millis(400);
    tokio::time::sleep(begins).await;
    let held = typed.run(&["get", "text", "h1"], "").await.unwrap_err();
    assert!(held.contains("a script of its own keeps it busy"), "{held}");
    let mut answers = vec![];
    // Each of them waits for 8 s, and the script is stopped after 30.
    for _ in 0..6 {
        answers.push(typed.run(&["get", "text", "h1"], "").await);
        if answers.last().is_some_and(Result::is_ok) {
            break;
        }
    }
    assert_eq!(answers.last().unwrap().as_deref(), Ok("Still here"), "{answers:?}");

    // Whoever goes elsewhere has not even to wait for that.
    typed.say(&["click", "-q", "text=Begin"]).await;
    tokio::time::sleep(begins).await;
    assert!(typed.say(&["goto", "-q", &format!("{site}/second")]).await.starts_with("✓ Second"));
    core.stop().await;
}
