//! Why a file does not open, in the words of a person: those of the core are for its log and name its own calls.

use crate::{texts::Text, words::Words};

const GONE: Text =
    Text("File not found\nBoite looked for {} in <folder>.", "Fichier introuvable\nBoite a cherché {} dans <folder>.");
const SPECIAL: Text = Text(
    "This file cannot be opened\n{} is not a regular file: a socket, a pipe or a device has no text to show.",
    "Ce fichier ne peut pas être ouvert\n{} n'est pas un fichier ordinaire : un socket, un tube ou un périphérique n'a pas de texte à montrer.",
);
const DENIED: Text = Text("Your account is not allowed to read it.", "Votre compte n'a pas le droit de le lire.");
const OUTSIDE: Text =
    Text("It is outside the folder of this conversation.", "Il est hors du dossier de cette conversation.");
const CHANGED: Text =
    Text("It changed while it was opened. Try again.", "Il a changé pendant son ouverture. Réessayez.");
const FAILED: Text = Text("This file could not be read.\n{}", "Ce fichier n'a pas pu être lu.\n{}");

pub(super) fn plain(words: &Words, problem: &str, path: &str, folder: &str) -> String {
    let is = |said: &str| problem.contains(said);
    let why = if is("path does not exist") || is("is no longer a directory") {
        return words.fill(GONE, path).replace("<folder>", folder);
    } else if is("path is not a file") {
        return words.fill(SPECIAL, path);
    } else if is("cannot be read by this user") {
        words.say(DENIED)
    } else if is("leaves the thread's working directory") {
        words.say(OUTSIDE)
    } else if is("changed while it was opened") {
        words.say(CHANGED)
    } else {
        problem
    };
    words.fill(FAILED, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_does_not_open_says_why_in_plain_words() {
        let said = |problem| plain(Words::of("en"), problem, "a/b.rs", "/site");
        assert_eq!(said("files.read path does not exist: a/b.rs"), "File not found\nBoite looked for a/b.rs in /site.");
        assert!(said("files.read path is not a file: a/b.rs").starts_with("This file cannot be opened\na/b.rs is"));
        assert!(said("files.read path cannot be read by this user: a/b.rs").ends_with("not allowed to read it."));
        assert!(said("files.read path leaves the thread's working directory: a/b.rs").contains("outside the folder"));
        assert!(said("files.read path changed while it was opened: a/b.rs").ends_with("Try again."));
        assert_eq!(said("The disk is gone."), "This file could not be read.\nThe disk is gone.");
    }
}
