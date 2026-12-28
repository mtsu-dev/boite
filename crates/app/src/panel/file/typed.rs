//! What a person typed in the files of their conversations and did not save. It outlives the tab, the conversation in
//! view and the window: it is written down next to what the window keeps, and comes back at the next start.

use crate::{disk, facts::Mark};
use api::{Problem, ThreadId, code};
use egui::{Context, mutex::Mutex};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// How long after the last letter it is written down, in seconds.
const PAUSE: f64 = 0.6;
const FOLDER: &str = "window-files";

pub type Shared = Arc<Mutex<Edit>>;

/// What is asked of a person who closes a file whose text is not saved.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Closing {
    #[default]
    No,
    /// They have not seen the question yet.
    Wished,
    Asked,
}

/// A text as the window has it: its lines end with one sign, and `returns` says that those of the file have two.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lines {
    pub text: String,
    pub returns: bool,
}

impl Lines {
    pub fn of(text: String) -> Self {
        let returns = text.contains('\n') && text.matches('\n').count() == text.matches("\r\n").count();
        Self { text: if returns { text.replace("\r\n", "\n") } else { text }, returns }
    }
}

#[derive(Default)]
pub struct Edit {
    pub text: String,
    /// What the file said when this began, or when it was last saved.
    pub disk: Lines,
    /// Another app left this, and not what the file said then.
    brought: bool,
    /// The save that is under way.
    pub leaving: Option<Mark>,
    /// Another one was asked for meanwhile: more may be typed since.
    pub again: bool,
    /// What it says now that somebody else wrote it, or why it cannot be read.
    pub theirs: Option<Result<Lines, String>>,
    /// Why it could not be saved.
    pub refused: Option<String>,
    pub closing: Closing,
    /// How many times it was saved: what was read of the file before is no longer true.
    pub saves: u64,
    /// When to write it down.
    due: Option<f64>,
}

impl Edit {
    pub fn is_dirty(&self) -> bool {
        self.text != self.disk.text
    }

    pub fn can_leave(&self) -> bool {
        self.is_dirty() && self.leaving.is_none()
    }

    pub fn typed(&mut self, now: f64) {
        self.due = Some(now + PAUSE);
    }

    /// The person takes this text and gives up theirs: a save they asked for before is over.
    pub fn choose(&mut self, disk: Lines) {
        (self.leaving, self.again) = (None, false);
        self.settle(disk);
    }

    /// Goes back to what the file says, or on from what it says now.
    fn settle(&mut self, disk: Lines) {
        self.text.clone_from(&disk.text);
        self.saved(disk);
    }

    /// The file says this from now on. What is typed since stays.
    pub fn saved(&mut self, disk: Lines) {
        (self.disk, self.theirs, self.due) = (disk, None, Some(0.0));
        if !self.is_dirty() {
            self.closing = Closing::No;
        }
    }

    /// Takes what the file says now. What is typed stays, with what somebody else wrote meanwhile beside it.
    pub fn meet(&mut self, now: Result<String, Problem>) {
        self.theirs = None;
        match now.map(Lines::of) {
            Ok(now) if std::mem::take(&mut self.brought) && now.text != self.text => self.disk = now,
            Ok(now) if !self.is_dirty() || now.text == self.text => self.settle(now),
            Ok(now) if now.text == self.disk.text => self.disk = now,
            Ok(now) => self.theirs = Some(Ok(now)),
            Err(problem) => self.theirs = Some(Err(problem.message)),
        }
    }

    pub fn written(&self) -> String {
        if self.disk.returns { self.text.replace('\n', "\r\n") } else { self.text.clone() }
    }
}

/// Whether nobody could look at the file, which says nothing of what is in it.
pub fn is_blind(problem: &Problem) -> bool {
    [code::UNAVAILABLE, code::INTERNAL].contains(&problem.code)
}

/// One of them, as it is written down.
#[derive(Serialize, Deserialize)]
struct Left {
    path: String,
    text: String,
    disk: Lines,
    #[serde(default)]
    brought: bool,
}

/// All of them, by their conversation and their path in it.
#[derive(Clone, Default)]
pub struct Typed(Arc<Mutex<All>>);

#[derive(Default)]
struct All {
    folder: PathBuf,
    of: HashMap<(ThreadId, String), Shared>,
}

impl Typed {
    /// With what the window left in this folder.
    pub fn new(folder: &Path) -> Self {
        Self(Arc::new(Mutex::new(All { folder: folder.join(FOLDER), of: HashMap::new() })))
    }

    /// The text of a file, with what was typed in it before, if anything was.
    pub fn of(&self, thread: ThreadId, path: &str) -> Shared {
        let mut all = self.0.lock();
        let All { folder, of } = &mut *all;
        let new = || {
            let left = disk::read(place(folder, thread, path)).ok();
            let left = left.and_then(|bytes| serde_json::from_slice::<Left>(&bytes).ok());
            let edit = left.filter(|left| left.path == path);
            let edit =
                edit.map(|left| Edit { text: left.text, disk: left.disk, brought: left.brought, ..Edit::default() });
            Arc::new(Mutex::new(edit.unwrap_or_default()))
        };
        of.entry((thread, path.into())).or_insert_with(new).clone()
    }

    /// Whether something would be lost with this tab. The person is then asked in it.
    pub fn holds(&self, thread: ThreadId, path: &str) -> bool {
        let edit = self.of(thread, path);
        let mut edit = edit.lock();
        let holds = edit.can_leave();
        if holds && edit.closing == Closing::No {
            edit.closing = Closing::Wished;
        }
        holds
    }

    /// The conversation is gone, and its files with it.
    pub fn forget(&self, thread: ThreadId) {
        let mut all = self.0.lock();
        all.of.retain(|(of, _), _| *of != thread);
        let _ = disk::remove_dir_all(all.folder.join(thread.to_string()));
    }

    /// Writes down what was typed a while ago. Gives what went wrong.
    pub fn tend(&self, ctx: &Context) -> Option<String> {
        let now = ctx.input(|input| input.time);
        let (problem, next) = self.keep(now);
        if let Some(next) = next {
            ctx.request_repaint_after(Duration::from_secs_f64(next - now));
        }
        problem
    }

    /// The window goes: nothing waits any longer.
    pub fn leave(&self) {
        self.keep(f64::INFINITY);
    }

    fn keep(&self, now: f64) -> (Option<String>, Option<f64>) {
        let mut all = self.0.lock();
        let All { folder, of } = &mut *all;
        let (mut problem, mut next) = (None, None::<f64>);
        of.retain(|(thread, path), shared| {
            let mut edit = shared.lock();
            if edit.due.is_some_and(|due| due <= now) {
                edit.due = None;
                let kept = keep(&place(folder, *thread, path), path, &edit);
                problem = kept.err().map(|error| error.to_string()).or(problem.take());
            }
            next = edit.due.map(|due| next.map_or(due, |next| next.min(due))).or(next);
            Arc::strong_count(shared) > 1 || edit.due.is_some() || edit.leaving.is_some() || edit.is_dirty()
        });
        (problem, next)
    }
}

/// Puts there what another app left of a file.
pub fn bring(folder: &Path, thread: ThreadId, path: &str, text: String) -> io::Result<()> {
    keep(&place(&folder.join(FOLDER), thread, path), path, &Edit { text, brought: true, ..Edit::default() })
}

/// Writes one down whole, or takes away what has nothing to say.
fn keep(place: &Path, path: &str, edit: &Edit) -> io::Result<()> {
    if !edit.is_dirty() {
        return disk::remove_file(place).or_else(|error| match error.kind() {
            io::ErrorKind::NotFound => Ok(()),
            _ => Err(error),
        });
    }
    let left = Left { path: path.into(), text: edit.text.clone(), disk: edit.disk.clone(), brought: edit.brought };
    if let Some(folder) = place.parent() {
        disk::create_dir_all(folder)?;
    }
    let beside = place.with_extension("new");
    disk::write(&beside, serde_json::to_vec(&left)?)?;
    disk::rename(beside, place)
}

/// A path may have signs that the name of a file may not, so it goes by a number made of it.
fn place(folder: &Path, thread: ThreadId, path: &str) -> PathBuf {
    let sign = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    let number = path.bytes().fold(0xcbf2_9ce4_8422_2325, sign);
    folder.join(thread.to_string()).join(format!("{number:016x}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn what_is_typed_is_written_down_until_it_is_saved() {
        let folder = std::env::temp_dir().join(format!("boite-typed-{}", std::process::id()));
        let (thread, path) = (ThreadId::new(), "notes/été.txt");
        let typed = Typed::new(&folder);
        let edit = typed.of(thread, path);
        edit.lock().meet(Ok("one\r\n".into()));
        edit.lock().text.push_str("two\n");
        edit.lock().typed(5.0);
        assert_eq!(typed.keep(5.1), (None, Some(5.0 + PAUSE)), "the person may still be typing");
        assert_eq!(typed.keep(6.0), (None, None));
        // Another window, on the same folder.
        let after = Typed::new(&folder);
        assert!(after.holds(thread, path) && !after.holds(thread, "notes/other.txt"));
        let edit = after.of(thread, path);
        assert_eq!(edit.lock().written(), "one\r\ntwo\r\n");
        let disk = Lines::of(edit.lock().written());
        edit.lock().saved(disk);
        after.leave();
        assert!(!Typed::new(&folder).holds(thread, path), "it is in the file");
        typed.leave();
        after.forget(thread);
        assert_eq!(fs::read_dir(folder.join(FOLDER)).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_lines_end_as_they_did_until_the_text_of_somebody_else_is_taken() {
        let mut edit = Edit::default();
        edit.meet(Ok("one\r\ntwo\r\n".into()));
        edit.text.push_str("three\n");
        edit.meet(Ok("one\nother\n".into()));
        assert_eq!(edit.written(), "one\r\ntwo\r\nthree\r\n");
        let theirs = edit.theirs.take().unwrap().unwrap();
        edit.choose(theirs);
        assert_eq!(edit.written(), "one\nother\n");
    }

    #[test]
    fn what_another_app_left_is_not_taken_for_a_file_that_changed() {
        let folder = std::env::temp_dir().join(format!("boite-brought-{}", std::process::id()));
        let thread = ThreadId::new();
        bring(&folder, thread, "notes.md", "mine\n".into()).unwrap();
        let edit = Typed::new(&folder).of(thread, "notes.md");
        edit.lock().meet(Ok("theirs\r\n".into()));
        assert!(edit.lock().is_dirty() && edit.lock().theirs.is_none());
        assert_eq!(edit.lock().written(), "mine\r\n");
        edit.lock().meet(Ok("changed since\r\n".into()));
        assert!(edit.lock().theirs.is_some());
        fs::remove_dir_all(folder).unwrap();
    }
}
