//! What the window does with its pages, one after the other, and what each has to say before the next.

use crate::tried::{HELD, Step, Wanted};
use app::web::{
    Deed, Event, Profile, Way,
    pick::{self, Picked},
};
use serde_json::json;

fn titled(title: &str) -> Wanted {
    let title = title.to_owned();
    Box::new(move |event| *event == Event::Title(title.clone()))
}

fn is(wanted: Event) -> Wanted {
    Box::new(move |event| *event == wanted)
}

/// The canvas wants this of the core, and says the word that only it knows.
fn asks(method: &'static str) -> Wanted {
    let wanted = format!(r#""method":"{method}""#);
    Box::new(
        move |event| matches!(event, Event::Said(said) if said.contains(&wanted) && said.contains(r#""key":"mine""#)),
    )
}

fn key(name: &str, shift: bool) -> String {
    format!("window.dispatchEvent(new KeyboardEvent('keydown', {{ key: '{name}', shiftKey: {shift} }}))")
}

pub fn steps(at: &str) -> Vec<Step> {
    let other = format!("{at}/other");
    let (wants, goes) = (format!("window.open('{other}')"), format!("location.href = '{other}'"));
    let mut all: Vec<Step> = vec![
        ("its title", Box::new(|tried| tried.open("/first", Profile::Default)), titled("page /first")),
        (
            "it goes to no file",
            Box::new(|tried| tried.run("location.href = 'boite://quit'")),
            is(Event::Refused("boite://quit".into())),
        ),
        ("it goes elsewhere", Box::new(move |tried| tried.run(&goes)), titled("page /other")),
        ("another window", Box::new(move |tried| tried.run(&wants)), is(Event::Window(other))),
        ("Escape", Box::new(|tried| tried.run(&key("Escape", false))), is(Event::Leaves(Way::Out))),
        (
            "Tab past the last field",
            Box::new(|tried| {
                tried.views[0].hold(true);
                tried.run("one.focus()");
                tried.run(&key("Tab", false));
            }),
            is(Event::Leaves(Way::After)),
        ),
        (
            "back",
            Box::new(|tried| {
                tried.views[0].hold(false);
                assert_eq!(tried.views[0].ways(), (true, false));
                tried.views[0].step(false);
            }),
            titled("page /first"),
        ),
        (
            "a person points at something",
            Box::new(|tried| {
                tried.run(&pick::begin("mine"));
                tried.run("one.click()");
            }),
            Box::new(|event| {
                let Event::Refused(url) = event else { return false };
                let picked = pick::chosen(url, "mine", "https://a.b/");
                matches!(picked, Some(Picked::One(one)) if one.selector == "#one")
            }),
        ),
        ("a jar", Box::new(|tried| tried.open("/jar", Profile::Default)), titled("jar empty")),
        ("the same jar", Box::new(|tried| tried.open("/jar", Profile::Default)), titled("jar mine")),
        (
            "the jar of another profile",
            Box::new(|tried| tried.open("/jar", Profile::Named("work".into()))),
            titled("jar empty"),
        ),
        ("no jar", Box::new(|tried| tried.open("/jar", Profile::Private)), titled("jar empty")),
        (
            "a page of ours says something",
            Box::new(|tried| {
                let html = "<!doctype html><title>ours</title><script>window.ipc.postMessage('ready')</script>";
                tried.ours(html.into());
            }),
            is(Event::Said("ready".into())),
        ),
        (
            "what is around the page of an agent",
            Box::new(|tried| tried.ours(app::host(tried.at.trim_start_matches("http://"), "/view", "</script>"))),
            Box::new(|event| matches!(event, Event::Done(_))),
        ),
        (
            "the page of an agent",
            Box::new(|tried| {
                let theme = "{scheme:'dark',vars:{'--color-background':'rgb(9 9 9)'}}";
                tried.run(&format!("boite.be({{theme:{theme},names:{{}},saved:false,large:false}})"));
                tried.run("boite.at(0,300)");
            }),
            is(Event::Said(r#"{"tall":123}"#.into())),
        ),
        ("what is around an app", Box::new(|tried| tried.ours(app::HOST.into())), is(Event::Said(r#""open""#.into()))),
        (
            "an app keeps its state",
            Box::new(|tried| {
                let html = "<script>boiteApp.save({ n: boiteApp.state + 1 })</script>";
                tried.run(&format!("boite.open({})", json!({ "name": "One", "html": html })));
                let theme = json!({ "scheme": "dark", "vars": {} });
                let now = json!({ "state": 1, "stateVersion": 7, "sources": {}, "theme": theme });
                tried.run(&format!("boite.be({now})"));
            }),
            is(Event::Said(r#"{"save":{"stateVersion":7,"json":"{\"n\":2}"}}"#.into())),
        ),
        (
            "the canvas asks for its designs",
            Box::new(|tried| {
                tried.ours(app::design_page(&tried.at, "mine").into());
                let theme = json!({ "scheme": "dark", "vars": {} });
                tried.run(&format!("boite.be({})", app::design_state(&theme, app::Words::of("en"), None, None)));
            }),
            asks("design.list"),
        ),
        (
            "it asks for the last one",
            Box::new(|tried| tried.run("boite.answer(1,[{slug:'shop',title:'Shop'}])")),
            asks("design.get"),
        ),
        (
            "it draws that one",
            Box::new(|tried| {
                let frame = json!({ "id": "phone", "title": "Phone", "file": "frames/phone.html", "x": 0, "y": 0,
                    "width": 390, "height": 844 });
                let document = json!({ "slug": "shop", "title": "Shop", "updatedAt": 1, "frames": [frame] });
                let frames = json!({ "phone": "<h1>Bikes</h1>" });
                let whole = json!({ "document": document, "frames": frames, "tokensCss": "", "assetUrls": {} });
                tried.run(&format!("boite.answer(2,{whole})"));
                // Its frame has the page of the design, or this never says a word.
                tried.run("setInterval(() => document.querySelector('[data-frame=phone] iframe') && ipc.postMessage('framed'), 50)");
            }),
            is(Event::Said("framed".into())),
        ),
        (
            "a page in a frame of ours",
            Box::new(|tried| tried.frame(false)),
            Box::new(|event| matches!(event, Event::Done(_))),
        ),
        (
            "the keyboard goes in it",
            Box::new(|tried| {
                // Now it is there to be placed and seen.
                tried.frame(false);
                tried.webs.does(HELD, &Deed::Enter);
            }),
            is(Event::Holds(true)),
        ),
        ("a press beside it brings the keyboard back", Box::new(|tried| tried.frame(true)), is(Event::Holds(false))),
    ];
    // The system lets go of what a page kept a while after that page closed.
    let ends: Vec<Step> = vec![
        (
            "the pages of a profile close",
            Box::new(|tried| {
                tried.views.clear();
                tried.open("/first", Profile::Default);
            }),
            titled("page /first"),
        ),
        ("the end of a profile", Box::new(|tried| tried.erase("work")), is(Event::Erased(None))),
    ];
    // On Linux it is a folder, and what comes next there counts on the program that these pages have.
    if cfg!(not(target_os = "linux")) {
        all.extend(ends);
    }
    // On Windows the profile cannot be opened again before the browser ends.
    if cfg!(target_os = "macos") {
        all.push((
            "its jar after its end",
            Box::new(|tried| tried.open("/jar", Profile::Named("work".into()))),
            titled("jar empty"),
        ));
    }
    all
}

/// What only the pages of Linux have: a program that can end without us.
#[cfg(target_os = "linux")]
pub fn beside() -> Vec<Step> {
    use crate::beside::{below, is_one};
    if is_one() {
        // This one waits to be killed.
        return vec![("nothing more", Box::new(|_| {}), Box::new(|_| false))];
    }
    vec![
        (
            "a frame in a page of ours is not heard",
            Box::new(|tried| {
                let at = &tried.at;
                let html = format!(
                    "<!doctype html><title>ours</title><iframe src={at}/frame></iframe><script>
                     onmessage = () => setTimeout(() => ipc.postMessage('the frame spoke'), 200)</script>"
                );
                tried.ours(html.into());
            }),
            is(Event::Said("the frame spoke".into())),
        ),
        (
            "the program ends by itself",
            Box::new(|tried| {
                assert!(!tried.heard.lock().unwrap().contains(&Event::Said("stolen".into())));
                let (id, _) = below(std::process::id()).into_iter().find(|(_, name)| name == "boite-page").unwrap();
                assert!(std::process::Command::new("kill").args(["-9", &id.to_string()]).status().unwrap().success());
            }),
            is(Event::Broke),
        ),
        ("another one opens", Box::new(|tried| tried.open("/again", Profile::Default)), titled("page /again")),
    ]
}
