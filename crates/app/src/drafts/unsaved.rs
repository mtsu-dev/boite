//! What is written here and that the core does not have, because it was away, slow, or refused it. It outlives the window,
//! in a file beside what the window keeps, until the core has it.

use super::{
    Drafts, Unsent, key,
    written::{ALONE, Sent, Written},
};
use crate::{app::Shown, files::File, kept::patient, texts::Text, web::points, words::Words};
use api::{
    Time,
    composer::{Input, Key, Record, Section, Value},
};
use serde::{Deserialize, Serialize};
use serde_json::Value as Any;
use std::{
    fs, io,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};

const FILE: &str = "window-unsaved.json";
const NEW: &str = "window-unsaved.new.json";
const NOT_SAVED: Text =
    Text("What you just wrote is not saved yet: {}", "Ce que vous venez d'écrire n'est pas encore enregistré : {}");
const NOT_READ: Text = Text(
    "Something that you wrote and did not send could not be read back. It is in {}",
    "Un texte que vous n'aviez pas envoyé n'a pas pu être relu. Il est dans {}",
);

/// One box.
#[derive(Serialize, Deserialize)]
struct Lost {
    key: Key,
    /// What the core had of it, to see what changed there since.
    base: Option<Record>,
    /// Nothing for one that was emptied.
    value: Option<Value>,
    /// What went to the core before, and which one it was to take the place of: it never said whether it took it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    went: Vec<(u64, Input)>,
    /// Which prompts of those the person took back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    withdrawn: Vec<String>,
}

/// The file, as it was written the last time.
#[derive(Default)]
pub(super) struct Unsaved {
    folder: PathBuf,
    /// What is there, once that is known. Nothing stands for no file.
    written: Option<Vec<u8>>,
    /// The one that is there could not be read: it goes elsewhere before another takes its place.
    is_unread: bool,
    /// Why the disk did not take it the last time.
    wrong: Option<String>,
    /// What the person has yet to be told.
    news: Vec<(Text, String)>,
    /// Puts the last one in its place, which may take the disk a while.
    settles: Option<JoinHandle<io::Result<()>>>,
    /// When to look at what became of it, or to try again.
    again: Option<f64>,
}

impl Drop for Unsaved {
    fn drop(&mut self) {
        self.settled();
    }
}

impl Unsaved {
    /// Waits until the last one is there, or could not be.
    fn settled(&mut self) {
        if let Some(settles) = self.settles.take() {
            let done = settles.join().unwrap_or_else(|_| Err(io::ErrorKind::Other.into()));
            if done.is_err() {
                self.written = None;
            }
            self.heard(done);
        }
    }

    /// The person is told once why the disk does not take it, until it does.
    fn heard(&mut self, done: io::Result<()>) {
        match done.map_err(|error| error.to_string()) {
            // It is not known yet.
            Ok(()) if self.settles.is_some() => {}
            Ok(()) => self.wrong = None,
            Err(why) if self.wrong.as_ref() == Some(&why) => {}
            Err(why) => {
                self.news.push((NOT_SAVED, why.clone()));
                self.wrong = Some(why);
            }
        }
    }

    /// Whether the disk is to be asked again, for it did not take the last one.
    pub(super) fn is_due(&mut self, now: f64) -> bool {
        if self.again.take_if(|again| *again <= now).is_none() {
            return false;
        }
        if self.settles.as_ref().is_some_and(JoinHandle::is_finished) {
            self.settled();
        }
        self.wrong.is_some()
    }

    /// When to look at the disk again, with one on its way there or one that it did not take.
    pub(super) fn looks(&mut self, now: f64) -> Option<f64> {
        let is_open = self.settles.is_some() || self.wrong.is_some();
        self.again = is_open.then(|| self.again.unwrap_or(now + ALONE));
        self.again
    }

    /// All of it or nothing, whatever happens meanwhile, and for this person alone. With nothing left there is no file.
    fn write(&mut self, lost: &[Lost]) -> io::Result<()> {
        let bytes = if lost.is_empty() { Vec::new() } else { serde_json::to_vec(lost)? };
        let is_there = |own: &Self| own.written.as_ref() == Some(&bytes);
        let is_settled = self.settles.as_ref().is_none_or(|settles| !settles.is_finished());
        if self.folder.as_os_str().is_empty() || is_there(self) && is_settled {
            return Ok(());
        }
        self.settled();
        if is_there(self) {
            return Ok(());
        }
        if self.is_unread {
            self.sets_apart()?;
        }
        let file = self.folder.join(FILE);
        if bytes.is_empty() {
            match fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        } else {
            fs::create_dir_all(&self.folder)?;
            let new = self.folder.join(NEW);
            let _ = fs::remove_file(&new);
            let mut open = fs::OpenOptions::new();
            open.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
            let mut open = open.open(&new)?;
            io::Write::write_all(&mut open, &bytes)?;
            // The one that is there stays until the disk has all of this one, or a computer that stops leaves neither.
            self.settles = Some(thread::spawn(move || {
                open.sync_all()?;
                drop(open);
                fs::rename(new, file)
            }));
            // They look at it right after.
            while cfg!(test) && self.settles.as_ref().is_some_and(|settles| !settles.is_finished()) {
                thread::yield_now();
            }
        }
        self.written = Some(bytes);
        Ok(())
    }

    /// Puts the file where nothing takes its place.
    fn sets_apart(&mut self) -> io::Result<PathBuf> {
        let mut places = (1..).map(|at| self.folder.join(format!("window-unsaved.unread-{at}.json")));
        let place = places.find(|place| !place.exists()).unwrap_or_default();
        fs::rename(self.folder.join(FILE), &place)?;
        self.is_unread = false;
        Ok(place)
    }

    /// The person is told that something there could not be read, and where it is.
    fn is_not_read(&mut self) {
        self.is_unread = true;
        let place = self.sets_apart().unwrap_or_else(|_| self.folder.join(FILE));
        self.news.push((NOT_READ, place.display().to_string()));
    }
}

impl Drafts {
    /// Takes back what the window that had this folder before could not have the core keep.
    pub(super) fn find(&mut self, folder: &Path) {
        self.unsaved.folder = folder.into();
        let bytes = match patient(|| fs::read(folder.join(FILE))) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(_) => return self.unsaved.is_not_read(),
        };
        let all = serde_json::from_slice::<Vec<Any>>(&bytes);
        let count = all.as_ref().map(Vec::len).ok();
        let lost = all.into_iter().flatten().filter_map(|lost| serde_json::from_value::<Lost>(lost).ok());
        let back = lost.filter_map(|lost| self.returns(lost).then_some(())).count();
        // What can be read is no less there for what cannot.
        if count == Some(back) {
            self.unsaved.written = Some(bytes);
        } else {
            self.unsaved.is_not_read();
            self.save();
        }
    }

    /// Whether the box of it is known.
    fn returns(&mut self, lost: Lost) -> bool {
        let Lost { key, base, value, .. } = &lost;
        let kept = value.as_ref().or(base.as_ref().and_then(|base| base.value.as_ref())).cloned();
        let record = Record { key: key.clone(), revision: 0, updated_at: Time(0), value: kept, private_mode: None };
        // One that was emptied before the core ever had it says nothing of where it was to begin.
        let emptied = || (key.section == Section::Drafts).then(|| Shown::Unsent(Unsent::known(key.id.clone(), None)));
        let Some(shown) = self.place(&record).or_else(emptied) else { return false };
        self.of(shown).returns(lost);
        true
    }

    /// Has the disk keep what the core did not take, and no more.
    pub(super) fn save(&mut self) {
        let lost = self.boxes.iter().filter(|(_, written)| written.is_lost && written.is_for_disk());
        let lost = lost.filter_map(|(shown, written)| {
            let went = written.puts().map(|sent| (sent.revision, sent.input.clone())).collect();
            let (base, value, withdrawn) = (written.base.clone(), written.value(*shown), written.withdrawn.clone());
            Some(Lost { key: key(*shown)?, base, value, went, withdrawn })
        });
        let mut lost: Vec<_> = lost.collect();
        lost.sort_by(|one, other| one.key.id.cmp(&other.key.id));
        let done = self.unsaved.write(&lost);
        self.unsaved.heard(done);
    }

    /// What went wrong on the disk, to be told once.
    pub fn trouble(&mut self, words: &Words) -> Vec<String> {
        self.unsaved.news.drain(..).map(|(what, why)| words.fill(what, why)).collect()
    }
}

impl Written {
    /// Whether the disk may have it: not what is private, nor what is already in the box of another machine.
    fn is_for_disk(&self) -> bool {
        !self.is_private() && !self.answers && (self.is_unsure() || self.sent.is_some())
    }

    /// Is again what it was when the window went. What was sent still goes: the core takes each prompt once, should it have
    /// this one already.
    fn returns(&mut self, Lost { base, value, went, withdrawn, .. }: Lost) {
        let revision = base.as_ref().map_or(0, |base| base.revision);
        base.into_iter().for_each(|base| self.take(base));
        // The core may have taken this one too as the window went.
        let last = (revision, value.as_ref().map(|value| value.input.clone()).unwrap_or_default());
        let went = went.into_iter().rev().chain([last]);
        self.unheard = went.map(|(revision, input)| Sent { number: 0, link: 0, revision, input, now: None }).collect();
        self.withdrawn = withdrawn;
        let known = std::mem::take(&mut self.queued);
        self.clear();
        let (input, draft, choice) =
            value.map_or_else(Default::default, |value| (value.input, value.draft, value.choice.flatten()));
        let Input { text, attachments, queued, more, .. } = input;
        let (waits, leaving): (Vec<_>, Vec<_>) =
            queued.into_iter().partition(|item| known.iter().any(|known| known.id == item.id));
        (self.queued, self.leaving) = (waits, leaving);
        self.points.before(points::read(&more), &text);
        self.text = text;
        self.files = attachments.into_iter().map(File::known).collect();
        self.choice = choice;
        self.dated(&more, draft.as_ref());
        self.worktree = draft.map(|draft| draft.worktree).or(self.worktree);
        self.typed(0.0);
        self.is_lost = true;
    }
}
