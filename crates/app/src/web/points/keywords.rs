//! The words Claude Code acts on anywhere in a prompt: `ultrathink` asks for its deepest thinking, `ultracode` lets it
//! run workflows. Other agents read them as plain words, and so does it on the model of somebody else.

use crate::{store::Store, theme::mix::hue};
use egui::{Color32, Stroke, TextFormat, text::LayoutJob};

const WORDS: [&str; 2] = ["ultrathink", "ultracode"];
/// Those of its models that act on them, by how their names begin.
const MODELS: [&str; 6] = ["claude", "opus", "sonnet", "haiku", "fable", "default"];

/// Whether they do anything there. Without a model it is the one Claude Code has itself.
pub fn work(store: &Store, provider: &str, model: Option<&str>) -> bool {
    let is_own = |model: &str| {
        let model = model.to_ascii_lowercase();
        let after = MODELS.iter().find_map(|own| model.strip_prefix(own));
        after.is_some_and(|after| !after.starts_with(|next: char| next.is_ascii_alphanumeric()))
    };
    store.provider(provider).is_some_and(|agent| agent.protocol == "claude-sdk") && model.is_none_or(is_own)
}

/// Where the next one is, from its first letter to after the last.
fn next(text: &str) -> Option<(usize, usize)> {
    let small = text.to_ascii_lowercase();
    let is_word = |near: Option<char>| near.is_some_and(|near| near.is_ascii_alphanumeric() || near == '_');
    let places = WORDS.iter().flat_map(|word| small.match_indices(word)).map(|(at, word)| (at, at + word.len()));
    places
        .filter(|(from, to)| !is_word(small[..*from].chars().next_back()) && !is_word(small[*to..].chars().next()))
        .min()
}

/// Adds a text, with these in colours: one in those of the rainbow, the other in the accent over a line.
pub fn add(job: &mut LayoutJob, mut text: &str, format: &TextFormat, ink: Color32) {
    while let Some((from, to)) = next(text) {
        job.append(&text[..from], 0.0, format.clone());
        let word = &text[from..to];
        if word.len() == WORDS[0].len() {
            for (nth, letter) in word.char_indices() {
                let color = hue(0.755, 0.141, 360.0 * (nth as f32 + 0.5) / word.len() as f32);
                job.append(&word[nth..nth + letter.len_utf8()], 0.0, TextFormat { color, ..format.clone() });
            }
        } else {
            job.append(word, 0.0, TextFormat { color: ink, underline: Stroke::new(1.0, ink), ..format.clone() });
        }
        text = &text[to..];
    }
    job.append(text, 0.0, format.clone());
}

#[cfg(test)]
mod tests {
    use super::next;

    #[test]
    fn a_word_is_one_only_when_it_stands_alone() {
        assert_eq!(next("Please ULTRATHINK, then ultracode"), Some((7, 17)));
        assert_eq!(next("é ultracode"), Some((3, 12)));
        for text in ["ultrathinking", "my_ultracode", "think"] {
            assert_eq!(next(text), None, "{text}");
        }
    }
}
