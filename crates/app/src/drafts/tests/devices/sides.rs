//! The two sides of a story: a device with its disk, and a core that has the box and starts prompts.

use super::*;

pub(super) struct Device {
    pub(super) folder: Rc<Folder>,
    /// What the window before this one left there is still to be read.
    pub(super) left: Option<Left>,
    /// What the disk has yet to take, for as long as it is slow, or takes nothing.
    pub(super) keeps: Vec<Keep>,
    pub(super) disk: Disk,
    /// Since when the disk does not have all that it was given.
    pub(super) behind: Option<f64>,
    pub(super) drafts: Drafts,
    /// What the core had, as the disk has it.
    pub(super) known: Vec<Record>,
    pub(super) said: VecDeque<Said>,
    /// What was asked of a core that starts: it hears of it before all that comes after.
    pub(super) held: Vec<(Letter, PutParams)>,
    /// Nothing goes to the core or comes from it until the device joins again.
    pub(super) is_cut: bool,
    pub(super) now: f64,
}

pub(super) struct Core {
    pub(super) record: Record,
    /// What each prompt that started says.
    pub(super) begun: Vec<(String, Vec<u32>)>,
    /// The prompts that were taken out of its queue.
    pub(super) out: HashSet<String>,
}

impl Device {
    /// What the window before this one left is still to be read.
    pub(super) fn opens(&mut self) {
        self.drafts = Drafts::default();
        self.keeps.clear();
        self.left = Some(self.drafts.left());
        // Nothing is written there before that.
        self.behind = Some(self.now);
    }

    pub(super) fn reads(&mut self) {
        if let Some(left) = self.left.take() {
            self.folder.gives(left, &mut self.drafts);
        }
    }

    pub(super) fn holds(&mut self, now: f64, is_away: bool) {
        if let Ok(known) = self.drafts.knows(now) {
            self.known = known.all;
        }
        match self.drafts.holds(now, is_away) {
            Ok(keep) => self.keeps.push(keep),
            Err(None) if self.keeps.is_empty() && self.left.is_none() => self.behind = None,
            Err(_) => {}
        }
        if self.disk != Disk::Slow {
            self.writes();
        } else if !self.keeps.is_empty() {
            self.behind.get_or_insert(self.now);
        }
    }

    /// The last one is there first: those before it have nothing to add.
    pub(super) fn writes(&mut self) {
        let broken = self.folder.full();
        let mut is_last = true;
        for keep in std::mem::take(&mut self.keeps).into_iter().rev() {
            // A file that is no longer needed goes from a full one too.
            if self.disk == Disk::Fails && !keep.held.is_empty() {
                // It says so of one that a later one made useless.
                if !wait(keep.write(&broken)) {
                    self.behind.get_or_insert(self.now);
                    is_last = false;
                }
                assert!(!broken.exists(), "this disk is not full");
            } else {
                assert!(wait(keep.write(&self.folder.unsent())));
                // The disk may take one from before after it refused the last.
                if is_last {
                    self.behind = None;
                }
            }
        }
    }

    /// The core takes a file that waited for it, if there is one.
    pub(super) fn gives(&mut self, shown: Shown) -> Option<u32> {
        let written = self.drafts.of(shown);
        let file = written.files.iter().chain(&written.owed).find(|file| file.waiting(None).is_some())?;
        let (number, bytes, name, word) = (file.number, file.bytes(), file.waiting(None)?.name, of_file(file));
        let named = Named { asset_id: name, kind: Kind::File, mime_type: "text/plain".into(), name: None };
        written.settles(number, Some((named, bytes)));
        written.typed(0.0);
        Some(word)
    }

    /// What the core was given and did not say that it took is to be given again.
    pub(super) fn waits(&mut self, shown: Shown) {
        for file in &mut self.drafts.of(shown).files {
            if let Some((_, _, whole)) = file.gives() {
                file.wait(Whole { file: whole, bytes: None });
            }
        }
    }
}

impl Core {
    pub(super) fn changes(&mut self) {
        self.record.revision += 1;
        self.record.updated_at.0 += 1;
    }

    pub(super) fn put(&mut self, asked: PutParams) -> PutAnswer {
        if asked.expected_revision != self.record.revision {
            return PutAnswer { accepted: false, record: self.record.clone() };
        }
        let mut value = asked.value;
        if let Some(Value { input, .. }) = &value {
            let files = input.queued.iter().flat_map(|item| &item.attachments).chain(&input.attachments);
            let unknown: Vec<_> = files.filter(|file| word(&file.asset_id).is_none()).collect();
            assert!(unknown.is_empty(), "the core knows none of {unknown:?}");
        }
        let waited = self.record.value.as_ref().map_or_else(Vec::new, |value| value.input.queued.clone());
        if value.is_none() && self.record.value.is_none() {
            return PutAnswer { accepted: true, record: self.record.clone() };
        }
        if let Some(value) = &mut value {
            // One that was taken out does not come back from who has yet to hear that it was here.
            let is_out = |id: &String| {
                self.out.contains(id) && asked.unheard.contains(id) && !waited.iter().any(|item| item.id == *id)
            };
            value.input.queued.retain(|item| self.begun.iter().all(|(id, _)| *id != item.id) && !is_out(&item.id));
        }
        let stays = value.as_ref().map_or(&[][..], |value| &value.input.queued);
        let gone = waited.into_iter().filter(|item| stays.iter().all(|one| one.id != item.id));
        self.out.extend(gone.map(|item| item.id));
        self.changes();
        self.record.value = value;
        PutAnswer { accepted: true, record: self.record.clone() }
    }
}
