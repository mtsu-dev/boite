//! A skill that only a person calls, by its name after a slash.

use super::{CALLED, config, make, told, write};
use crate::{
    core::{Core, Folder},
    devices::paired,
};
use api::{
    Empty, Method,
    brain::{Commands, Config, Configure, Get},
    code,
};
use serde_json::{Value, json};
use std::fs;

/// The names that a menu offers.
async fn names(core: &Core) -> Vec<String> {
    core.call::<Commands>(Empty {}).await.into_iter().map(|command| command.name).collect()
}

#[tokio::test]
async fn a_name_calls_a_skill_at_the_start_of_a_prompt_and_nowhere_else() {
    let folder = Folder::new();
    let (root, mut core) = (make(&folder), Core::start(&folder).await);
    // Its agent has a command of that name.
    write(&root, &[("skills/shout/SKILL.md", &CALLED.replace("tidy", "shout"))]);
    write(&root, &[("skills/empty/SKILL.md", &CALLED.replace("tidy", "empty").replace("Tidy this:", ""))]);
    core.call::<Configure>(config(&root)).await;
    let thread = core.thread(&folder).await.id;
    for (prompt, heard) in [
        ("/tidy", "Tidy this:"),
        ("/tidy the index", "Tidy this: the index"),
        ("/tidy\nthese lines", "Tidy this:\nthese lines"),
        ("/release", "/release"),
        ("/missing hello", "/missing hello"),
        ("/tidy-extra", "/tidy-extra"),
        ("before /tidy", "before /tidy"),
        (" /tidy", " /tidy"),
        ("/TIDY", "/TIDY"),
        ("Hello", "Hello"),
        ("/empty hello", "/empty hello"),
        ("/shout hello", "HELLO"),
    ] {
        core.turn(thread, prompt).await;
        assert_eq!(core.last_words(thread).await, heard, "{prompt}");
        assert_eq!(core.said(thread).await.last().unwrap(), prompt, "the person reads what they wrote");
    }

    // One that is called in the middle of a turn is no other.
    let turn = core.prompt(thread, "/hear\n/pause 20").await;
    core.steer(&turn, "/tidy the attic").await;
    core.done(turn.id).await;
    assert!(core.last_words(thread).await.contains("Tidy this: the attic"), "{}", core.last_words(thread).await);

    // The folder goes, and a prompt is what it was. No turn could begin while its rules are for every agent.
    core.call::<Configure>(Config { enabled: false, ..config(&root) }).await;
    fs::remove_dir_all(&root).unwrap();
    assert!(names(&core).await.is_empty());
    core.turn(thread, "/tidy hello").await;
    assert_eq!(core.last_words(thread).await, "/tidy hello");
    core.stop().await;
}

#[tokio::test]
async fn skills_that_are_called_need_a_folder_and_no_shared_rules() {
    let folder = Folder::new();
    let (root, mut core) = (make(&folder), Core::start(&folder).await);
    // What an agent was started with is known while it lives.
    core.keep_agents().await;
    let phone = paired(&core).await;
    let offered = json!([{ "name": "tidy", "description": "Tidy up a page", "hint": null }]);
    core.call::<Configure>(config(&root)).await;
    let heard = async |given: &Value| assert_eq!(phone.raw(Commands::NAME, &json!({})).await.unwrap(), *given);
    heard(&offered).await;
    assert_eq!(phone.call::<Get>(&Empty {}).await.unwrap_err().code, code::REFUSED, "a phone reads no more of it");

    // Its rules are for nobody. Its skills are still there for the person.
    core.call::<Configure>(Config { enabled: false, ..config(&root) }).await;
    heard(&offered).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/tidy next").await;
    assert_eq!(core.last_words(thread).await, "Tidy this: next");
    let said = told(&folder, thread);
    assert!(!said.contains("Always say please") && !said.contains("Before a release"), "{said}");
    core.call::<Configure>(Config::default()).await;
    heard(&json!([])).await;
    core.turn(thread, "/tidy next").await;
    assert_eq!(core.last_words(thread).await, "/tidy next");
    core.stop().await;
}

#[tokio::test]
async fn the_name_of_a_skill_that_is_called_is_one_word() {
    let folder = Folder::new();
    let (root, core) = (make(&folder), Core::start(&folder).await);
    for (place, name) in [("padded", "\" /custom \""), ("slashes", "//twice"), ("words", "my skill"), ("slash", "/")] {
        let text = CALLED.replace("name: tidy", &format!("name: {name}"));
        write(&root, &[(&format!("skills/{place}/SKILL.md"), &text)]);
    }
    let status = core.call::<Configure>(config(&root)).await;
    let mut offered = names(&core).await;
    offered.sort_unstable();
    assert_eq!(offered, ["custom", "tidy", "twice"]);
    let of = |place: &str| status.entries.iter().find(|it| it.path == format!("skills/{place}/SKILL.md")).unwrap();
    assert_eq!((&*of("padded").name, &*of("slashes").name), ("custom", "twice"));
    for place in ["words", "slash"] {
        assert!(of(place).error.as_ref().unwrap().contains("command token"), "{:?}", of(place));
    }
    core.stop().await;
}
