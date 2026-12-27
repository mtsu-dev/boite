//! The words that no dictionary of the system has, with one of three words in the place of those of the system.

use super::{
    Core, Window,
    speed::{frame, told},
};
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use std::{
    env, fs,
    process::{Command, id},
    thread,
    time::{Duration, Instant},
};

/// Where Hunspell looks first.
const DICTIONARIES: &str = "DICPATH";
const LEARN: &str = "Add to the dictionary";

/// The environment names the dictionaries, and it is that of the whole process: the test runs again in one of its own.
/// Says whether this is the one.
fn reads(test: &str) -> bool {
    if env::var_os(DICTIONARIES).is_some() {
        return true;
    }
    let folder = env::temp_dir().join(format!("boite-app-words-{test}-{}", id()));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("en_US.aff"), "SET UTF-8\nTRY aeiounrst\n").unwrap();
    fs::write(folder.join("en_US.dic"), "3\nsea\nis\nwide\n").unwrap();
    let mut again = Command::new(env::current_exe().unwrap());
    let ended = again
        .args([&*format!("spelling::{test}"), "--exact", "--nocapture", "--include-ignored"])
        .env(DICTIONARIES, &folder)
        .status();
    fs::remove_dir_all(folder).unwrap();
    assert!(ended.unwrap().success());
    false
}

/// Presses the second button on the first word of the box. Says whether it has a menu.
fn asks(window: &mut Window) -> bool {
    let pos = window.harness.get_by_role(Role::MultilineTextInput).rect().left_top() + vec2(10.0, 10.0);
    window.harness.event(Event::PointerMoved(pos));
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Secondary, Modifiers::NONE);
        window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        window.harness.step();
    }
    window.harness.step();
    window.harness.query_by_label(LEARN).is_some()
}

/// The dictionaries are read beside the window.
fn asks_at_last(window: &mut Window) {
    let start = Instant::now();
    while !asks(window) {
        assert!(start.elapsed() < super::STUCK, "the word has no menu");
        thread::sleep(Duration::from_millis(20));
    }
}

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("{text:?} in the box"), |window| {
        window.get_by_role(Role::MultilineTextInput).value().unwrap_or_default() == text
    });
}

#[test]
fn a_word_that_no_dictionary_has_is_replaced_or_learned() {
    if !reads("a_word_that_no_dictionary_has_is_replaced_or_learned") {
        return;
    }
    let Some(core) = Core::paced("spelling", 0) else { return };
    core.conversation("Spelled", "First");
    let mut window = core.window();
    window.click("Spelled");
    window.see("First");
    window.gone("Stop");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("seea is wide");
    window.harness.step();
    asks_at_last(&mut window);
    window.click("sea");
    holds(&mut window, "sea is wide");
    window.gone(LEARN);

    // The keyboard is still in the box, after the new word.
    window.harness.get_by_role(Role::MultilineTextInput).type_text(" ");
    window.harness.step();
    holds(&mut window, "sea  is wide");
    assert!(!asks(&mut window), "a right word has no menu");
}

#[test]
fn a_word_is_learned_and_the_setting_ends_it() {
    if !reads("a_word_is_learned_and_the_setting_ends_it") {
        return;
    }
    let Some(core) = Core::paced("spelling-learned", 0) else { return };
    core.conversation("Spelled", "First");
    let mut window = core.window();
    window.click("Spelled");
    window.see("First");
    window.gone("Stop");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("mochi is wide");
    window.harness.step();
    asks_at_last(&mut window);
    window.click(LEARN);
    window.gone(LEARN);
    assert!(!asks(&mut window), "it is right from now on");
    core.keeps(|kept| kept["spelling"]["words"][0] == "mochi");

    window.key(Modifiers::COMMAND, Key::A);
    window.harness.get_by_role(Role::MultilineTextInput).type_text("seea is wide");
    window.harness.step();
    asks_at_last(&mut window);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone(LEARN);
    window.click("Settings");
    window.click("General");
    window.flip("Check spelling");
    window.click("Back to conversations");
    window.gone("Back to conversations");
    window.see("First");
    holds(&mut window, "seea is wide");
    assert!(!asks(&mut window), "nothing is wrong once it is off");
}

/// A letter at the end of a long message where every other word is wrong, looked up and not.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_a_long_message() {
    if !reads("speed_of_a_long_message") {
        return;
    }
    let Some(core) = Core::paced("speed-spelling", 0) else { return };
    core.conversation("Spelled", "First");
    let mut window = core.window();
    window.click("Spelled");
    window.see("First");
    window.gone("Stop");
    let words: Vec<String> = (0..2_000).map(|nth| if nth % 2 == 0 { "wide".into() } else { cipher(nth) }).collect();
    window.harness.get_by_role(Role::MultilineTextInput).type_text(&words.join(" "));
    window.harness.step();
    window.wait();
    for on in [true, false] {
        let mut taken = Vec::new();
        for letter in " is wide".chars().cycle().take(200) {
            window.harness.get_by_role(Role::MultilineTextInput).type_text(&letter.to_string());
            (0..3).for_each(|_| frame(&mut window, &mut taken));
        }
        told(if on { "2,000 words looked up" } else { "2,000 words" }, taken);
        if on {
            window.click("Settings");
            window.click("General");
            window.flip("Check spelling");
            window.click("Back to conversations");
            window.gone("Back to conversations");
        }
    }
}

/// A word of its own for each number, in letters.
fn cipher(nth: usize) -> String {
    format!("q{}", nth.to_string().bytes().map(|digit| char::from(digit - b'0' + b'a')).collect::<String>())
}
