//! What a hand lights with the pointer, wherever it begins, and what a copy has of it.

use super::{
    Core, Window,
    speed::{frame, left_alone, told},
};
use app::App;
use egui::{
    CursorIcon, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, OutputCommand, PointerButton, Pos2, Rect,
    TouchPhase, Vec2, accesskit::Role, pos2, vec2,
};
use egui_kittest::{
    Harness,
    kittest::{By, Queryable},
};
use std::time::{Duration, Instant};

const SAID: &str = "First of all\n\nSee [the map](https://example.com/map) of it\n\n- One\n- Two\n\n| North | South |\n| --- | --- |\n\
| 24 | 31 |\n\n```\nlet a = 1;\n  let b;\n```\n\nLast of all";
/// The same as a page of the web gives it to the clipboard, without the word of its button.
const COPIED: &str =
    "First of all\n\nSee the map of it\n\nOne\nTwo\nNorth\tSouth\n24\t31\nlet a = 1;\n  let b;\nLast of all";

impl Window<'_> {
    /// Where these words are in the answer: what was asked has them too, before it.
    #[track_caller]
    fn words(&self, text: &str) -> Rect {
        let all = self.harness.query_all(By::new().role(Role::Label).label_contains(text));
        all.last().unwrap_or_else(|| panic!("no {text}")).rect()
    }

    fn button(&mut self, button: PointerButton, pos: Pos2, pressed: bool) {
        let modifiers = self.harness.ctx.input(|input| input.modifiers);
        self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        self.harness.run_steps(1);
    }

    fn moves(&mut self, to: Pos2) {
        self.harness.event(Event::PointerMoved(to));
        self.harness.run_steps(1);
    }

    /// Presses where the way begins, and lets go where it ends.
    fn drags(&mut self, way: &[Pos2]) {
        self.moves(way[0]);
        self.button(PointerButton::Primary, way[0], true);
        for pair in way.windows(2) {
            for step in 1..=4 {
                self.moves(pair[0].lerp(pair[1], step as f32 / 4.0));
            }
        }
        self.button(PointerButton::Primary, way[way.len() - 1], false);
        // The next press is no second one of the same click.
        self.harness.run_steps(8);
    }

    fn presses(&mut self, at: Pos2, times: usize) {
        self.moves(at);
        for _ in 0..times {
            self.button(PointerButton::Primary, at, true);
            self.button(PointerButton::Primary, at, false);
        }
    }

    /// Turns the wheel over the page, until it stands still.
    fn rolls(&mut self, by: f32) {
        self.moves(pos2(760.0, 300.0));
        let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);
        let source = MouseWheelSource::Wheel;
        self.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, by), phase, modifiers, source });
        self.wait();
    }

    /// Rolls down until these words are in view: a page draws some that are not yet.
    #[track_caller]
    fn brings(&mut self, text: &str) -> Rect {
        for _ in 0..60 {
            if self.words(text).bottom() < 700.0 {
                break;
            }
            self.rolls(-120.0);
        }
        let place = self.words(text);
        assert!(place.top() > 60.0 && place.bottom() < 700.0, "{text} is at {place:?}");
        place
    }

    /// Rolls to the end of the conversation, whose last words are these.
    #[track_caller]
    fn ends(&mut self, text: &str) {
        for _ in 0..30 {
            self.rolls(-90_000.0);
            let all = self.harness.query_all(By::new().role(Role::Label).label_contains(text));
            let is_there = all.last().is_some_and(|last| last.rect().bottom() < 800.0);
            if is_there && self.harness.query_by_label("Jump to newest").is_none() {
                return;
            }
        }
        panic!("it never came to {text}");
    }

    /// Where a drag along a line begins to take these first words of it: on the second half of their last letter.
    #[track_caller]
    fn end_of(&mut self, line: Rect, words: &str) -> Pos2 {
        for by in 1..line.width() as usize {
            let at = line.left_center() + vec2(by as f32, 0.0);
            self.drags(&[line.left_center() - vec2(20.0, 0.0), at]);
            if self.takes_away() == words {
                return at;
            }
        }
        panic!("no drag takes {words}");
    }

    /// What a copy takes now.
    pub(super) fn takes_away(&mut self) -> String {
        self.harness.event(Event::Copy);
        self.copied()
    }

    fn copied(&mut self) -> String {
        for _ in 0..4 {
            self.harness.step();
            let copied = self.harness.output().platform_output.commands.iter().find_map(|command| match command {
                OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
            if let Some(copied) = copied {
                return copied;
            }
        }
        String::new()
    }
}

/// A conversation where this was said, at rest. The core may put a line before the first words of an answer.
fn said<'a>(core: &'a Core, text: &str) -> Window<'a> {
    let thread = core.conversation("Words", &format!("Here\n\n{text}"));
    core.rests(thread);
    let mut window = core.window();
    window.click("Words");
    window.see("Retry this answer");
    // It opens at the first thing that nobody read.
    window.rolls(-90_000.0);
    window
}

#[test]
fn a_drag_begins_beside_the_words_as_well_as_on_them() {
    let Some(core) = Core::paced("lit-beside", 0) else { return };
    let mut window = said(&core, SAID);
    let (first, last) = (window.words("First of all"), window.words("Last of all"));
    let (before, after) = (first.left_center(), last.right_center());
    let begins = [
        ("on the words", before + vec2(1.0, 0.0)),
        ("at the edge of what holds them", before - vec2(4.0, 0.0)),
        ("far to their left", before - vec2(28.0, 0.0)),
        ("between two paragraphs", first.left_top() - vec2(20.0, 3.0)),
    ];
    for (what, from) in begins {
        window.drags(&[from, first.center(), last.center(), after + vec2(2.0, 0.0)]);
        assert_eq!(window.takes_away(), COPIED, "begun {what}");
    }
    let ends = [("to their right", after + vec2(200.0, 0.0)), ("under the last", after + vec2(200.0, 14.0))];
    for (what, from) in ends {
        window.drags(&[from, last.center(), first.center(), before - vec2(20.0, 0.0)]);
        assert_eq!(window.takes_away(), COPIED, "begun {what}, upwards");
    }
    // Over a link, which does not open, and over a code from the side of its box.
    let map = window.words("See ");
    window.drags(&[map.left_center() - vec2(20.0, 0.0), map.center(), map.right_center() + vec2(60.0, 0.0)]);
    assert_eq!(window.takes_away(), "See the map of it");
    let code = window.words("let a = 1;");
    window.drags(&[code.left_top() + vec2(-9.0, 6.0), code.center(), code.right_bottom() + vec2(60.0, -6.0)]);
    assert_eq!(window.takes_away(), "let a = 1;\n  let b;");
}

#[test]
fn a_press_lights_a_word_or_a_paragraph_and_shift_goes_on() {
    let Some(core) = Core::paced("lit-presses", 0) else { return };
    let mut window = said(&core, "The first station is grey\n\nThe second station isn't");
    let (first, second) = (window.words("The first"), window.words("The second"));
    let at = |line: Rect, share: f32| pos2(line.left() + line.width() * share, line.center().y);
    window.presses(at(first, 0.5), 2);
    assert_eq!(window.takes_away(), "station");
    window.harness.run_steps(8);
    window.presses(at(first, 0.5), 3);
    assert_eq!(window.takes_away(), "The first station is grey");
    window.harness.run_steps(8);
    // On all of its last letter it is still that word, and not the space after it.
    let last = window.end_of(second, "The second");
    window.presses(last, 2);
    assert_eq!(window.takes_away(), "second");
    window.harness.run_steps(8);
    // From what was asked to the answer of it.
    let asked =
        window.harness.query_all(By::new().role(Role::Label).label_contains("The second")).next().unwrap().rect();
    let work = window.words("Work silently");
    let begins = [
        ("on its last line", asked.left_bottom() + vec2(1.0, -8.0)),
        ("under it, between the two", pos2(asked.left() - 20.0, asked.bottom() + (work.top() - asked.bottom()) * 0.4)),
    ];
    for (what, from) in begins {
        window.drags(&[from, first.center(), first.right_center() + vec2(40.0, 0.0)]);
        let both = window.takes_away();
        let is_whole =
            both.starts_with("The second station isn't\n\n") && both.ends_with("Here\n\nThe first station is grey");
        assert!(is_whole, "begun {what}: {both:?}");
    }
    // It goes on by words, and the first of them stays whole on the way back.
    window.presses(at(first, 0.5), 1);
    window.drags(&[at(first, 0.5), at(second, 0.6)]);
    assert_eq!(window.takes_away(), "station is grey\n\nThe second station");
    // A press clears it, and one with Shift goes on from there.
    window.presses(first.left_center() - vec2(20.0, 0.0), 1);
    assert_eq!(window.takes_away(), "");
    window.harness.run_steps(8);
    window.harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
    window.presses(second.right_center() + vec2(30.0, 0.0), 1);
    window.harness.event(Event::ModifiersChanged(Modifiers::NONE));
    assert_eq!(window.takes_away(), "The first station is grey\n\nThe second station isn't");
}

#[test]
fn a_drag_past_the_edge_scrolls_and_keeps_what_left_the_view() {
    let Some(core) = Core::paced("lit-scrolls", 0) else { return };
    let rows: Vec<_> = (1..=90).map(|nth| format!("Row {nth} of them")).collect();
    let mut window = said(&core, &format!("/think Why\n{}", rows.join("\n\n")));
    let last = window.words("Row 90 of");
    let from = last.right_center() + vec2(80.0, 0.0);
    window.moves(from);
    window.button(PointerButton::Primary, from, true);
    let above = pos2(last.left() - 20.0, 20.0);
    let is_there = |window: &Window, text: &str| {
        let mut all = window.harness.query_all_by_role_and_label(Role::Label, text);
        all.any(|one| one.rect().top() > 60.0)
    };
    // The pointer stays where it is: the page comes to it.
    for _ in 0..400 {
        if is_there(&window, "Row 40 of them") {
            break;
        }
        window.moves(above);
    }
    assert!(is_there(&window, "Row 40 of them"), "the page stayed where it was");
    assert!(!is_there(&window, "Row 90 of them"));
    let row = window.words("Row 40 of");
    window.moves(row.left_center() - vec2(20.0, 0.0));
    window.moves(window.words("Row 40 of").left_center() - vec2(20.0, 0.0));
    let at = window.words("Row 40 of").left_center() - vec2(20.0, 0.0);
    window.button(PointerButton::Primary, at, false);
    assert_eq!(window.takes_away(), rows[39..].join("\n\n"));
    // Nobody asks for a frame once it is over, and all of it is still lit further on.
    assert_eq!(left_alone(&mut window, Duration::from_secs(2)), 0);
    assert_eq!(window.takes_away(), rows[39..].join("\n\n"));
}

#[test]
fn a_file_that_is_only_read_gives_the_lines_that_left_the_view() {
    let Some(core) = Core::paced("lit-file", 0) else { return };
    core.conversation("Words", "Read [the count](count.txt:300)");
    // It is not in UTF-8, and is not changed here.
    let rows: Vec<_> = (1..=400).map(|nth| format!("Bike {nth} \u{e9}")).collect();
    let bytes: Vec<_> = rows.join("\n").chars().map(|sign| sign as u8).collect();
    std::fs::write(core.folder.join("site/count.txt"), bytes).unwrap();
    let mut window = core.window();
    // No font of the tests has the sign that stands for what is not UTF-8.
    window.harness.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    window.click("Words");
    window.follow("the count");
    window.see("Bike 300 \u{fffd}");
    window.wait();
    let last = window.words("Bike 300 ");
    window.moves(last.right_center() + vec2(8.0, 0.0));
    window.button(PointerButton::Primary, last.right_center() + vec2(8.0, 0.0), true);
    let over = pos2(last.left() - 4.0, 20.0);
    let is_there = |window: &Window| window.harness.query_all_by_label_contains("Bike 300 ").next().is_some();
    for _ in 0..400 {
        if !is_there(&window) {
            break;
        }
        window.moves(over);
    }
    assert!(!is_there(&window), "the file stayed where it was");
    window.button(PointerButton::Primary, over, false);
    let read = window.takes_away();
    let first: usize = read.split(' ').nth(1).and_then(|nth| nth.parse().ok()).expect("a line begins it");
    let rows: Vec<_> = rows[first - 1..300].iter().map(|row| row.replace('\u{e9}', "\u{fffd}")).collect();
    assert_eq!(read, rows.join("\n"));
    // Both chords may come in one frame.
    let all =
        Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
    window.harness.input_mut().events.extend([all, Event::Copy]);
    let all = window.copied();
    assert!(all.starts_with("Bike 1 ") && all.lines().count() == 400, "{} lines", all.lines().count());
}

#[test]
fn everything_said_is_lit_with_a_chord_and_copied_from_a_menu() {
    let Some(core) = Core::paced("lit-all", 0) else { return };
    let thread = core.conversation("Words", "The oldest\n\nof them");
    core.rests(thread);
    (1..12).for_each(|nth| core.goes_on(thread, &format!("Question {nth}\n\n{}", "It is long.\n\n".repeat(20))));
    core.goes_on(thread, "The newest");
    let mut window = core.window();
    window.click("Words");
    window.see("Question 1");
    window.ends("The newest");
    let last = window.words("The newest");
    window.presses(last.left_center() - vec2(24.0, 0.0), 1);
    window.key(Modifiers::COMMAND, Key::A);
    let all = window.takes_away();
    assert!(
        all.starts_with("The oldest\n\nof them\n\n") && all.contains("The oldest\n\nof them\n\nQuestion 1\n\n"),
        "{all:?}"
    );
    assert!(all.ends_with("The newest") && all.contains("It is long.\n\nThe newest\n\n"), "{all:?}");
    // The second button leaves it lit, and its menu copies the same.
    let named = |window: &Harness<App>| -> Vec<Rect> {
        window.query_all_by_role_and_label(Role::Button, "Copy").map(|button| button.rect()).collect()
    };
    window.moves(last.center());
    window.harness.run_steps(2);
    let before = named(&window.harness);
    window.button(PointerButton::Secondary, last.center(), true);
    window.button(PointerButton::Secondary, last.center(), false);
    window.until("its menu", |window| named(window).len() > before.len());
    let copy = named(&window.harness).into_iter().find(|place| !before.contains(place)).unwrap().center();
    window.moves(copy);
    window.button(PointerButton::Primary, copy, true);
    window.button(PointerButton::Primary, copy, false);
    assert_eq!(window.copied(), all);
}

#[test]
fn an_answer_that_goes_on_leaves_what_is_lit() {
    let Some(core) = Core::paced("lit-streams", 0) else { return };
    let thread = core.conversation("Words", "Here\n\nIt stays lit");
    core.rests(thread);
    let mut window = core.window();
    window.click("Words");
    window.see("Retry this answer");
    window.wait();
    let line = window.words("It stays lit");
    window.drags(&[line.left_center() - vec2(20.0, 0.0), line.right_center() + vec2(20.0, 0.0)]);
    core.goes_on(thread, "/slow 5\nMuch more is said under it, a word at a time");
    window.see("Much more is said under it, a word at a time");
    window.harness.event(Event::PointerGone);
    window.wait();
    assert_eq!(window.takes_away(), "It stays lit");
}

#[test]
fn what_a_page_says_is_lit_too() {
    let Some(core) = Core::paced("lit-pages", 0) else { return };
    core.conversation("Words", "Hello");
    let mut window = core.window();
    window.page("General");
    window.see("Expand change previews by default");
    window.wait();
    let line = window.brings("Expand change previews by default");
    window.drags(&[line.left_center() - vec2(10.0, 0.0), line.right_center() + vec2(20.0, 0.0)]);
    assert_eq!(window.takes_away(), "Expand change previews by default");
}

#[test]
fn one_thing_is_lit_at_a_time() {
    let Some(core) = Core::paced("lit-one", 0) else { return };
    let lines: String = (1..=60).map(|nth| format!("bike {nth}\n")).collect();
    core.write("bikes.txt", &lines);
    core.commits();
    core.write("bikes.txt", &lines.replace("bike 50\n", "bike fifty\n"));
    let mut window = said(&core, "Said here");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    window.see("+ bike fifty");
    window.wait();
    let line = window.words("Said here");
    let beside = |line: Rect| [line.left_center() - vec2(6.0, 0.0), line.right_center() + vec2(12.0, 0.0)];
    window.drags(&beside(line));
    assert_eq!(window.takes_away(), "Said here");
    // The lines of a change, without their numbers and their signs.
    let (first, last) = (window.words("bike 49"), window.words("bike 51"));
    window.drags(&[beside(first)[0], first.center(), last.center(), beside(last)[1]]);
    assert_eq!(window.takes_away(), "bike 49\nbike 50\nbike fifty\nbike 51");
    // The hand is that of a text over the words, and in the rest of their line.
    window.moves(line.center());
    window.harness.step();
    assert_eq!(window.harness.output().platform_output.cursor_icon, CursorIcon::Text);
    window.drags(&beside(line));
    assert_eq!(window.takes_away(), "Said here");
    // The box has its own, and nothing else stays lit beside it.
    let field = window.harness.get_all_by_role(Role::MultilineTextInput).last().unwrap().rect();
    window.presses(field.center(), 1);
    window.harness.event(Event::Text("In the box".into()));
    window.harness.run_steps(2);
    window.key(Modifiers::COMMAND, Key::A);
    assert_eq!(window.takes_away(), "In the box");
    window.key(Modifiers::NONE, Key::ArrowRight);
    assert_eq!(window.takes_away(), "");
}

/// How long a frame takes while a hand lights words in 500 messages, and that nothing goes on after it.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_a_selection() {
    let Some(core) = Core::paced("speed-lit", 0) else { return };
    let thread = core.conversation("Words", SAID);
    core.rests(thread);
    (1..250).for_each(|_| core.goes_on(thread, SAID));
    let mut window = core.window();
    window.click("Words");
    window.see("Last of all");
    window.ends("Last of all");
    let last = window.words("Last of all");
    assert!(last.top() > 60.0 && last.bottom() < 800.0, "it is at {last:?}");
    let (from, mut taken) = (last.right_center() + vec2(60.0, 0.0), Vec::new());
    for nth in 0..200 {
        window.harness.event(Event::PointerMoved(from - Vec2::splat(nth as f32)));
        frame(&mut window, &mut taken);
    }
    told("a pointer that only moves", taken);
    let mut taken = Vec::new();
    window.moves(from);
    window.button(PointerButton::Primary, from, true);
    for nth in 0..200 {
        window.harness.event(Event::PointerMoved(from - Vec2::splat(nth as f32)));
        frame(&mut window, &mut taken);
    }
    told("a drag in view", taken);
    println!("  {} letters are lit", window.takes_away().len());
    let mut taken = Vec::new();
    for _ in 0..400 {
        window.harness.event(Event::PointerMoved(pos2(last.left(), 10.0)));
        frame(&mut window, &mut taken);
    }
    told("a drag past the edge", taken);
    window.button(PointerButton::Primary, pos2(last.left(), 10.0), false);
    println!("  {} letters are lit", window.takes_away().len());
    window.key(Modifiers::COMMAND, Key::A);
    // One frame alone is less than what the count of a processor can tell.
    let start = Instant::now();
    let all = window.takes_away();
    let (took, said) = (start.elapsed().as_secs_f64() * 1000.0, all.matches("Last of all").count());
    println!("a copy of all of it: {took:.1} ms for {} letters of {said} messages", all.len());
    assert_eq!(left_alone(&mut window, Duration::from_secs(10)), 0);
}
