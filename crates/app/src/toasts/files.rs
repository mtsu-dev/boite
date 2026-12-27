//! What became of the files of a conversation when what was said was taken back, or put back. It stays until it is put
//! away, or until the next time.

use crate::{texts::Text, theme::icon, words::Words};
use api::branches::{Files, FilesStatus, GitFiles};

const BACK: Text = Text("Files put back", "Fichiers rétablis");
const BACK_ONE: Text = Text(
    "1 file is back as the removed turns left it.",
    "1 fichier est revenu tel que les tours retirés l’avaient laissé.",
);
const BACK_MANY: Text = Text(
    "{} files are back as the removed turns left them.",
    "{} fichiers sont revenus tels que les tours retirés les avaient laissés.",
);
const BEFORE: Text = Text("Files restored", "Fichiers restaurés");
const BEFORE_ONE: Text = Text(
    "1 file the removed turns changed is back as it was.",
    "1 fichier modifié par les tours retirés est revenu à son état d’avant.",
);
const BEFORE_MANY: Text = Text(
    "{} files the removed turns changed are back as they were.",
    "{} fichiers modifiés par les tours retirés sont revenus à leur état d’avant.",
);
const LEFT: Text = Text("Files left as they are", "Fichiers laissés tels quels");
const LEFT_ONE: Text = Text(
    "{} may hold work from a Git operation of the removed turns (a pull, a merge, a stash), so it was not put back.",
    "{} contient peut-être du travail venu d'une opération Git des tours retirés (pull, merge, stash)\u{a0}: le fichier n'a pas été restauré.",
);
const LEFT_MANY: Text = Text(
    "{count} files may hold work from a Git operation of the removed turns (a pull, a merge, a stash), so they were not put back: {paths}.",
    "{count} fichiers contiennent peut-être du travail venu d'une opération Git des tours retirés (pull, merge, stash)\u{a0}: ils n'ont pas été restaurés ({paths}).",
);
const AND_MORE: Text = Text("and {} more", "et {} autres");
const NO_COPY: Text = Text(
    "The messages were rewound, but this edit has no complete file backup. The code could not be restored.",
    "Les messages ont été rembobinés, mais cette modification n'a pas de sauvegarde complète des fichiers. Le code n'a pas pu être restauré.",
);
const BUSY: Text = Text(
    "The messages were rewound. Another agent is still working in this folder, so the files were left as they are.",
    "Les messages ont été rembobinés. Un autre agent travaille encore dans ce dossier, les fichiers sont donc restés tels quels.",
);

/// How many of those that stay as they are have their name said.
const NAMED: usize = 3;

/// Which way the conversation went.
#[derive(Clone, Debug)]
pub enum Moved {
    /// What was said was taken back.
    Taken(Files),
    /// It is there again.
    Back(Files),
}

/// What the card says.
#[derive(Debug, PartialEq, Eq)]
pub struct Told {
    pub mark: char,
    pub title: &'static str,
    pub said: String,
}

fn count(words: &Words, count: usize, one: Text, many: Text) -> String {
    if count == 1 { words.say(one).to_string() } else { words.fill(many, count) }
}

/// Those that git and somebody else both changed.
fn left(words: &Words, git: &GitFiles) -> String {
    let named = &git.refused_paths[..git.refused_paths.len().min(NAMED)];
    let mut paths = named.join(", ");
    let more = git.refused.saturating_sub(named.len());
    if more > 0 {
        paths = format!("{paths} {}", words.fill(AND_MORE, more));
    }
    if git.refused == 1 {
        return words.fill(LEFT_ONE, paths);
    }
    words.say(LEFT_MANY).replace("{count}", &git.refused.to_string()).replace("{paths}", &paths)
}

impl Moved {
    /// Why the files did not follow, when that is a failure.
    pub fn failed(&self, words: &'static Words) -> Option<&'static str> {
        let Self::Taken(files) = self else { return None };
        let why = if files.busy == Some(true) { BUSY } else { NO_COPY };
        (files.status == FilesStatus::Unavailable).then(|| words.say(why))
    }

    /// Nothing when no file moved.
    pub fn told(&self, words: &'static Words) -> Option<Told> {
        let (files, title, one, many) = match self {
            Self::Taken(files) => (files, BEFORE, BEFORE_ONE, BEFORE_MANY),
            Self::Back(files) => (files, BACK, BACK_ONE, BACK_MANY),
        };
        let refused = files.git.as_ref().filter(|git| git.refused > 0 && matches!(self, Self::Taken(_)));
        if let Some(git) = refused {
            return Some(Told { mark: icon::MERGE, title: words.say(LEFT), said: left(words, git) });
        }
        let moved = files.status == FilesStatus::Restored && files.count > 0;
        moved.then(|| Told { mark: icon::HISTORY, title: words.say(title), said: count(words, files.count, one, many) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(status: FilesStatus, count: usize) -> Files {
        Files { status, count, ..Files::default() }
    }

    #[test]
    fn what_became_of_the_files_is_said_once() {
        let words = Words::of("en");
        let said = |moved: Moved| moved.told(words).map(|told| (told.title, told.said));
        let one = said(Moved::Taken(files(FilesStatus::Restored, 1))).unwrap();
        assert_eq!(one, ("Files restored", "1 file the removed turns changed is back as it was.".into()));
        let two = said(Moved::Back(files(FilesStatus::Restored, 2))).unwrap();
        assert_eq!(two, ("Files put back", "2 files are back as the removed turns left them.".into()));
        assert_eq!(said(Moved::Taken(files(FilesStatus::Unchanged, 0))), None);

        let mut both = files(FilesStatus::Restored, 2);
        let paths = ["a", "b", "c", "d"].map(String::from).to_vec();
        both.git = Some(GitFiles { kept: 0, refused: 5, refused_paths: paths });
        let (title, text) = said(Moved::Taken(both)).unwrap();
        assert_eq!(title, "Files left as they are");
        assert!(text.starts_with("5 files may") && text.ends_with("put back: a, b, c and 2 more."), "{text}");
    }

    #[test]
    fn files_that_could_not_follow_are_a_failure() {
        let words = Words::of("en");
        let mut lost = files(FilesStatus::Unavailable, 0);
        assert!(Moved::Taken(lost.clone()).failed(words).unwrap().contains("no complete file backup"));
        lost.busy = Some(true);
        assert!(Moved::Taken(lost.clone()).failed(words).unwrap().contains("Another agent"));
        assert_eq!(Moved::Back(lost).failed(words), None);
        assert_eq!(Moved::Taken(files(FilesStatus::Restored, 1)).failed(words), None);
    }
}
