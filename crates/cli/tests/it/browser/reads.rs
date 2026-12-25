//! What an agent reads of a page and types into it, where pages differ from what is usual.

use super::{Typed, pages::serve, start, target};
use crate::core::{Core, Folder};
use std::net::TcpListener;

/// A tab on a page that has nothing yet.
async fn blank<'a>(folder: &'a Folder, core: &Core) -> Typed<'a> {
    let typed = Typed { folder, thread: core.thread(folder).await.id };
    typed.say(&["open", "-q", &format!("{}/second", serve())]).await;
    typed
}

#[tokio::test]
async fn what_an_element_shows_in_its_slots_is_read() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = blank(&folder, &core).await;
    let made = r#"
      document.body.innerHTML = '<x-card><b slot="title">Given title</b><button>Buy</button></x-card><div role="heading">Part</div>';
      document.querySelector('x-card').attachShadow({ mode: 'open' }).innerHTML =
        '<p><slot name="title"></slot></p><slot></slot><slot name="price"><i>No price</i></slot>'; 1"#;
    typed.say(&["eval", made]).await;
    let page = typed.say(&["snapshot"]).await;
    let order = ["Given title", "button \"Buy\"", "No price", "heading \"Part\""].map(|what| page.find(what));
    assert!(order.iter().all(Option::is_some) && order.is_sorted(), "{page}");
    assert!(page.contains("[level=2]"), "{page}");
    typed.say(&["click", "-q", &target(&page, "button \"Buy\"")]).await;

    // A box that only a script made a button of.
    let made = "document.body.innerHTML = '<div id=card>Open the card</div>'; card.onclick = () => document.title = 'Opened'; 1";
    typed.say(&["eval", made]).await;
    let page = typed.say(&["snapshot", "-i"]).await;
    typed.say(&["click", "-q", &target(&page, "clickable \"Open the card\"")]).await;
    assert_eq!(typed.say(&["get", "title"]).await, "Opened");

    // The page changes between the look for such boxes and the snapshot: nothing else is taken for one.
    let made =
        "document.body.innerHTML = '<div>Only words</div><div id=card>Open the card</div>'; card.onclick = () => {};
      document.querySelectorAll = what => {
        queueMicrotask(() => document.body.prepend(document.createElement('hr')));
        return Document.prototype.querySelectorAll.call(document, what);
      }; 1";
    typed.say(&["eval", made]).await;
    let page = typed.say(&["snapshot"]).await;
    assert!(!page.contains("clickable \"Only words\"") && page.contains("Only words"), "{page}");
    core.stop().await;
}

/// A script may cut a text in the middle of a character.
#[tokio::test]
async fn words_cut_in_the_middle_of_a_character_are_read() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = blank(&folder, &core).await;
    assert_eq!(typed.say(&["eval", r"'cut \ud83d'"]).await, "cut \u{FFFD}");
    core.stop().await;
}

#[tokio::test]
async fn a_key_is_pressed_with_those_held_for_it() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = blank(&folder, &core).await;
    let made = "document.body.innerHTML = '<input id=in>'; window.keys = [];
      for (const kind of ['keydown', 'keyup']) addEventListener(kind, event =>
        keys.push([kind.slice(3), event.code, event.key, +event.ctrlKey, +event.shiftKey].join(' '))); 1";
    typed.say(&["eval", made]).await;
    typed.say(&["focus", "-q", "#in"]).await;
    typed.say(&["press", "-q", "Shift+a"]).await;
    assert_eq!(typed.say(&["get", "value", "#in"]).await, "A");
    typed.say(&["eval", "keys.length = 0"]).await;
    typed.say(&["press", "-q", "Control+Shift+x"]).await;
    let keys = typed.say(&["eval", "keys.join()"]).await;
    // As a keyboard says it: each key with those that are down by then.
    assert_eq!(
        keys.split(',').collect::<Vec<_>>(),
        [
            "down ControlLeft Control 1 0",
            "down ShiftLeft Shift 1 1",
            "down KeyX X 1 1",
            "up KeyX X 1 1",
            "up ShiftLeft Shift 1 0",
            "up ControlLeft Control 0 0",
        ]
    );
    core.stop().await;
}

/// A page that keeps one call open to be told of news is as quiet as it ever gets.
#[tokio::test]
async fn a_page_that_listens_to_its_server_is_idle() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = blank(&folder, &core).await;
    // It takes the call and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let call = format!("fetch('http://{}/news', {{ mode: 'no-cors' }}); 1", silent.local_addr().unwrap());
    typed.say(&["eval", &call]).await;
    typed.say(&["wait", "--load", "networkidle"]).await;
    core.stop().await;
}

#[tokio::test]
async fn a_wait_is_over_once_what_it_names_shows() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = blank(&folder, &core).await;
    for wait in [&["wait", "#late"][..], &["wait", "text=Here it is"], &["wait", "--text", "Here it is"]] {
        let made = "document.body.innerHTML = ''; setTimeout(() => document.body.innerHTML = '<p id=late>Here it is</p>', 300); 1";
        typed.say(&["eval", made]).await;
        typed.say(wait).await;
        assert_eq!(typed.say(&["get", "text", "#late"]).await, "Here it is", "{wait:?}");
    }
    let never = typed.run(&["wait", "#never", "--timeout", "200"], "").await.unwrap_err();
    assert!(never.contains("wait timed out after 200 ms"), "{never}");
    core.stop().await;
}

#[tokio::test]
async fn a_long_answer_and_many_complaints_are_kept() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = blank(&folder, &core).await;
    typed.say(&["network"]).await;
    let asks = "fetch('/save', { method: 'POST', body: 'long '.repeat(300_000) }).then(said => said.text()).then(text => text.length)";
    assert_eq!(typed.say(&["eval", asks]).await, "1500000");
    let calls = typed.say(&["network", "--filter", "save"]).await;
    let call = typed.say(&["network", calls.split("  ").next().unwrap()]).await;
    assert!(call.contains("the response body is cut at"), "{call}");
    typed.say(&["eval", "for (let nth = 0; nth < 150; nth++) console.log(`line ${nth}.`); 1"]).await;
    assert!(typed.say(&["diagnostics"]).await.contains("line 0."));
    core.stop().await;
}
