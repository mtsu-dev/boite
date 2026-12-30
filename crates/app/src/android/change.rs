//! What a keyboard did to the text of a field, as egui hears it from the input method of a desktop.

use egui::{
    Context, Event, Id, ImeEvent, Key, Modifiers,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use std::ops::Range;

/// The text that both sides have.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub text: Vec<char>,
    pub held: (usize, usize),
    pub word: Option<Range<usize>>,
}

pub fn put(ctx: &Context, id: Id, (from, to): (usize, usize)) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
    state.store(ctx, id);
}

pub fn press(events: &mut Vec<Event>, key: Key, modifiers: Modifiers) {
    let key = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    events.extend([key(true), key(false)]);
}

/// Has egui write it. A new line that comes alone is nothing to it, but for its key.
fn writes(events: &mut Vec<Event>, text: String) {
    if text == "\n" {
        press(events, Key::Enter, Modifiers::SHIFT);
    } else {
        events.push(Event::Ime(ImeEvent::Commit(text)));
    }
}

/// What egui has to hear for one text to become the other: where its caret is first, then what comes there. `offers`
/// gives a new line to what is offered over the box.
pub fn changes(was: &Copy, now: &Copy, offers: bool) -> (Option<(usize, usize)>, Vec<Event>) {
    if was.word.is_none() && was.text == now.text {
        // A word that the keyboard takes up again changes nothing yet: egui would select it. Nor does what it only says
        // again, while a finger may still be selecting from the right to the left.
        return ((was.held != now.held).then_some(now.held), Vec::new());
    }
    let same = |(one, other): &(&char, &char)| one == other;
    // What was written or deleted ends at the caret, or after it: of the same letters in a row, it is not the last one.
    let start = was.text.iter().zip(&now.text).take_while(same).count().min(now.held.0);
    // The word is given whole, whatever changed in it. No line ends within one.
    let word = now.word.clone().filter(|word| !now.text[word.clone()].contains(&'\n'));
    let start = word.as_ref().map_or(start, |word| start.min(word.start));
    let end = was.text[start..].iter().rev().zip(now.text[start..].iter().rev()).take_while(same).count();
    let (mut old, mut new) = (was.text.len() - end, now.text.len() - end);
    let written = |range: Range<usize>| now.text[range].iter().collect::<String>();
    let mut events = Vec::new();

    if let Some(word) = word {
        let more = word.end.saturating_sub(new);
        (old, new) = (old + more, new + more);
        if new == word.end {
            if start < word.start {
                writes(&mut events, written(start..word.start));
            }
            let within = |at: usize| at.clamp(word.start, word.end) - word.start;
            let active_range_chars = Some(within(now.held.0)..within(now.held.1));
            events.push(Event::Ime(ImeEvent::Preedit { text: written(word.clone()), active_range_chars }));
            return (Some((start, old)), events);
        }
    }
    if start == old && start == new {
        // Nothing but the caret moved, or the word is no more one that may change.
        return match &was.word {
            Some(word) => (Some((word.start, word.end)), vec![Event::Ime(ImeEvent::Commit(written(word.clone())))]),
            None => (Some(now.held), events),
        };
    }
    let added = written(start..new);
    match &*added {
        "" => {
            let gone = ImeEvent::DeleteSurrounding { before_chars: 0, after_chars: old - start };
            // The second ends the word that was being written, if egui has one, and is nothing to it otherwise.
            events.extend([Event::Ime(gone), Event::Ime(ImeEvent::Commit(String::new()))]);
            return (Some((start, start)), events);
        }
        _ => {
            // A new line is a key: what is offered over the box takes it.
            let (before, ends) = added.strip_suffix('\n').map_or((&*added, false), |before| (before, true));
            if !before.is_empty() {
                writes(&mut events, before.into());
            }
            if ends {
                press(&mut events, Key::Enter, if offers { Modifiers::NONE } else { Modifiers::SHIFT });
            }
        }
    }
    (Some((start, old)), events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{KeyboardShortcut, RawInput, TextEdit};

    /// The box of a message, with the keyboard.
    struct Box {
        ctx: Context,
        text: String,
    }

    impl Box {
        fn new() -> Self {
            let mut new = Self { ctx: Context::default(), text: String::new() };
            new.ctx.memory_mut(|memory| memory.request_focus(Id::unique("box")));
            new.frame(Vec::new());
            new
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput { events, ..RawInput::default() };
            let text = &mut self.text;
            let mut drawn = self.ctx.run_ui(input, |ui| {
                let keys = KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);
                TextEdit::multiline(text).id(Id::unique("box")).return_key(keys).show(ui);
            });
            drawn.textures_delta.clear();
        }

        fn hears(&mut self, was: &Copy, now: &Copy) {
            let (at, events) = changes(was, now, false);
            if let Some(at) = at {
                put(&self.ctx, Id::unique("box"), at);
            }
            let composes = matches!(events.last(), Some(Event::Ime(ImeEvent::Preedit { .. })));
            self.frame(events);
            let state = TextEditState::load(&self.ctx, Id::unique("box")).unwrap();
            let range = state.cursor.char_range().unwrap();
            let has = [range.primary.index.0, range.secondary.index.0];
            // egui selects the word that is being written. Where the caret goes otherwise is said after the frame.
            match &now.word {
                Some(word) if composes => {
                    assert_eq!((has[0].min(has[1]), has[0].max(has[1])), (word.start, word.end), "{was:?} to {now:?}");
                }
                _ => put(&self.ctx, Id::unique("box"), now.held),
            }
        }
    }

    fn copy(text: &str, at: usize, word: Option<Range<usize>>) -> Copy {
        Copy { text: text.chars().collect(), held: (at, at), word }
    }

    #[test]
    fn a_box_has_what_the_keyboard_wrote() {
        // Each one is what a keyboard does to the text before it: a word that grows, that is corrected as it ends, and
        // that is taken again later; what is deleted within one and before it; and what is far from the caret.
        let story = [
            copy("", 0, None),
            copy("H", 1, Some(0..1)),
            copy("Helo", 4, Some(0..4)),
            copy("Hello ", 6, None),
            copy("Hello wr", 8, Some(6..8)),
            copy("Hello w", 7, Some(6..7)),
            copy("Hello world", 11, Some(6..11)),
            copy("Hello world", 11, None),
            copy("Hello world", 3, Some(0..5)),
            copy("Hello world", 8, Some(6..11)),
            copy("Hello world", 1, Some(0..5)),
            copy("Hullo world", 5, Some(0..5)),
            copy("Hullo\nworld", 6, None),
            copy("Hullo\nworl", 10, None),
            copy("Hullo\nwords\n", 12, None),
            copy("Hullo\n\u{1f600}", 7, None),
            copy("Hullo\n", 6, None),
            copy("\u{e9}t\u{e9}", 3, Some(0..3)),
            copy("", 0, None),
        ];
        let mut field = Box::new();
        for two in story.windows(2) {
            field.hears(&two[0], &two[1]);
            assert_eq!(field.text, two[1].text.iter().collect::<String>(), "{:?} to {:?}", two[0], two[1]);
        }
    }

    /// What was pasted then took the place of the whole word.
    #[test]
    fn a_word_that_is_taken_up_again_is_not_selected() {
        let (was, now) = (copy("Hello", 5, None), copy("Hello", 3, Some(0..5)));
        assert_eq!(changes(&was, &now, false), (Some((3, 3)), Vec::new()));
        let (at, events) = changes(&was, &copy("Hullo", 5, Some(0..5)), false);
        assert_eq!((at, events.len()), (Some((0, 5)), 1));
    }

    /// It may be selected from the right to the left, which the keyboard knows nothing of.
    #[test]
    fn what_the_keyboard_says_again_puts_the_caret_nowhere() {
        let held = Copy { held: (4, 7), ..copy("One two", 7, None) };
        assert_eq!(changes(&held, &held, false), (None, Vec::new()));
        // The end of a word is news, even if the caret stays within it: egui leaves it after the word.
        let (at, events) = changes(&copy("Helxlo", 4, Some(0..6)), &copy("Helxlo", 4, None), false);
        assert_eq!((at, events), (Some((0, 6)), vec![Event::Ime(ImeEvent::Commit("Helxlo".into()))]));
    }

    /// A secret is so many points to the keyboard: which one it deleted is known by its caret alone.
    #[test]
    fn what_is_deleted_is_before_the_caret() {
        let (at, events) = changes(&copy("***", 1, None), &copy("**", 0, None), false);
        assert_eq!(at, Some((0, 0)));
        assert_eq!(events[0], Event::Ime(ImeEvent::DeleteSurrounding { before_chars: 0, after_chars: 1 }));
    }

    /// Whatever a keyboard does between two frames, both sides have the same text after them.
    #[test]
    fn a_box_follows_any_keyboard() {
        let mut seed = 7_u64;
        let mut roll = |most: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % (most + 1)
        };
        for story in 0..300 {
            let mut field = Box::new();
            let mut was = copy("", 0, None);
            for step in 0..40 {
                let mut text = was.text.clone();
                let from = roll(text.len());
                let to = (from + roll(4)).min(text.len());
                let letters: Vec<char> =
                    (0..roll(5)).map(|_| ['a', 'b', ' ', '\u{e9}', '\u{1f600}', '\n'][roll(5)]).collect();
                let end = from + letters.len();
                text.splice(from..to, letters);
                let word = (roll(1) == 0 && end > from).then_some(from..end);
                let now = Copy { text, held: (end, end), word };
                field.hears(&was, &now);
                let has: Vec<char> = field.text.chars().collect();
                assert_eq!(has, now.text, "story {story}, step {step}: {was:?} to {now:?}");
                was = now;
            }
        }
    }
}
