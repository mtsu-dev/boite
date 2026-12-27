//! How what was typed in a file is saved. It goes on when the file is no longer in view, or its tab closed.

use super::{
    edit::{REFUSED, unlike, whole},
    typed::{Lines, Shared, is_blind},
};
use crate::{
    facts::Mark,
    link::Link,
    panel::{Surface, files::split},
    store::{News, Store},
    texts::Text,
    words::Words,
};
use api::{
    Problem, ThreadId,
    files::{FileContent, FileParams, Read, Write, WriteParams, Written},
};

const ELSEWHERE: Text = Text(
    "{} changed on the disk since you opened it. Nothing was saved.",
    "{} a changé sur le disque depuis son ouverture. Rien n'a été enregistré.",
);

/// The core answered about a file that is being saved.
pub struct Saving {
    thread: ThreadId,
    path: String,
    mark: Mark,
    step: Step,
}

enum Step {
    Read(Result<FileContent, Problem>),
    /// What was sent is in the file, or why not.
    Written(Lines, Result<Written, Problem>),
}

/// The core writes without a look at what is there, so the file is read again first.
pub fn save(link: &Link, thread: ThreadId, path: &str, edit: &Shared) {
    let mut edit = edit.lock();
    edit.again = edit.leaving.is_some();
    if edit.can_leave() {
        let (path, mark) = (path.to_string(), Mark::next());
        (edit.leaving, edit.refused) = (Some(mark), None);
        let params = FileParams { thread_id: thread, path: path.clone() };
        link.try_ask::<Read>(params, move |file| News::File(Saving { thread, path, mark, step: Step::Read(file) }));
    }
}

/// Whatever the file says now.
pub fn write(link: &Link, thread: ThreadId, path: &str, edit: &Shared) {
    let mut edit = edit.lock();
    let mark = Mark::next();
    (edit.leaving, edit.refused) = (Some(mark), None);
    let (path, sent) = (path.to_string(), Lines { text: edit.text.clone(), returns: edit.disk.returns });
    let params = WriteParams { thread_id: thread, path: path.clone(), text: edit.written(), only_new: false };
    link.try_ask::<Write>(params, move |written| {
        News::File(Saving { thread, path, mark, step: Step::Written(sent, written) })
    });
}

impl Saving {
    pub fn surface(&self) -> (ThreadId, Surface) {
        (self.thread, Surface::File(self.path.clone()))
    }

    /// Goes on with it. Gives what stands in the way, for a person who no longer looks at the file.
    pub fn hear(self, link: &Link, store: &Store, words: &Words) -> Option<String> {
        let shared = store.typed.of(self.thread, &self.path);
        let mut edit = shared.lock();
        let is_awaited = edit.leaving.take_if(|mark| *mark == self.mark).is_some();
        let again = is_awaited && std::mem::take(&mut edit.again);
        match self.step {
            // The person chose another text since: that one leaves when they say so.
            Step::Read(_) | Step::Written(_, Err(_)) if !is_awaited => return None,
            Step::Read(Err(problem)) if is_blind(&problem) => edit.refused = Some(problem.message),
            Step::Read(file) => {
                edit.meet(whole(&file).unwrap_or_else(|| Err(unlike())));
                if edit.theirs.is_some() {
                    return Some(words.fill(ELSEWHERE, split(&self.path).0));
                }
                if edit.is_dirty() {
                    drop(edit);
                    write(link, self.thread, &self.path, &shared);
                }
                return None;
            }
            Step::Written(sent, Ok(_)) => {
                edit.saves += 1;
                edit.saved(sent);
                if again {
                    drop(edit);
                    save(link, self.thread, &self.path, &shared);
                }
                return None;
            }
            Step::Written(_, Err(problem)) => edit.refused = Some(problem.message),
        }
        let why = edit.refused.as_ref()?;
        Some(format!("{}: {}", split(&self.path).0, words.fill(REFUSED, why)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::Typed;
    use api::files::Content;
    use std::time::Duration;

    #[test]
    fn a_save_ends_when_its_person_takes_the_text_of_somebody_else() {
        let folder = std::env::temp_dir().join(format!("boite-chosen-{}", std::process::id()));
        let link = Link::new(&crate::desk::Desk::plain(folder.clone()), || {}).unwrap();
        let store = Store { typed: Typed::new(&folder), ..Store::default() };
        let (thread, path) = (ThreadId::new(), "site/list.txt");
        let edit = store.typed.of(thread, path);
        edit.lock().text = "eggs".into();
        save(&link, thread, path, &edit);
        let mark = edit.lock().leaving.unwrap();
        // The answer is late. The person has seen what the file says, takes it, and types on.
        edit.lock().choose(Lines::of("coffee".into()));
        edit.lock().text.push_str(" and tea");
        let content =
            Content::Text { text: "coffee".into(), truncated: false, language: None, lossy: false, url: None };
        let read = FileContent { path: path.into(), bytes: 6, modified_at: api::Time(0), content };
        let late = Saving { thread, path: path.into(), mark, step: Step::Read(Ok(read)) };
        assert_eq!(late.hear(&link, &store, Words::of("en")), None);
        assert!(edit.lock().can_leave(), "nothing is on its way to the file");
    }

    #[test]
    fn a_save_asked_for_during_another_follows_it() {
        let folder = std::env::temp_dir().join(format!("boite-again-{}", std::process::id()));
        let link = Link::new(&crate::desk::Desk::plain(folder.clone()), || {}).unwrap();
        let store = Store { typed: Typed::new(&folder), ..Store::default() };
        let (thread, path) = (ThreadId::new(), "site/list.txt");
        let edit = store.typed.of(thread, path);
        edit.lock().text = "eggs".into();
        write(&link, thread, path, &edit);
        let mark = edit.lock().leaving.unwrap();
        edit.lock().text.push_str(" and tea");
        save(&link, thread, path, &edit);
        let written = Written { bytes: 4, modified_at: api::Time(0) };
        let first =
            Saving { thread, path: path.into(), mark, step: Step::Written(Lines::of("eggs".into()), Ok(written)) };
        assert_eq!(first.hear(&link, &store, Words::of("en")), None);
        assert!(edit.lock().leaving.is_some_and(|next| next != mark), "what was typed since is on its way");
    }

    #[test]
    fn a_core_that_is_away_is_no_change_on_the_disk() {
        // Nothing says there where a core listens.
        let folder = std::env::temp_dir().join(format!("boite-away-{}", std::process::id()));
        let link = Link::new(&crate::desk::Desk::plain(folder.clone()), || {}).unwrap();
        let store = Store { typed: Typed::new(&folder), ..Store::default() };
        let (thread, path) = (ThreadId::new(), "site/list.txt");
        let edit = store.typed.of(thread, path);
        edit.lock().text = "eggs".into();
        save(&link, thread, path, &edit);
        assert!(edit.lock().leaving.is_some());
        let saving = loop {
            match link.news.recv_timeout(Duration::from_secs(60)).expect("an answer") {
                News::File(saving) => break saving,
                // Why there is no core.
                _ => continue,
            }
        };
        let said = saving.hear(&link, &store, Words::of("en")).unwrap();
        assert!(said.starts_with("list.txt: This file could not be saved. The connection"), "{said}");
        let edit = edit.lock();
        assert!(edit.can_leave() && edit.theirs.is_none() && edit.refused.is_some());
    }
}
