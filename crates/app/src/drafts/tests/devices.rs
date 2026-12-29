//! People who write for a long time on one or two devices, over a core that is away, slow, refuses, and starts prompts: no
//! word, file or pin is ever lost, no prompt starts twice or waits once it was deleted, and with one device nothing is
//! there twice or comes back.

use super::{
    super::{
        held::{Keep, Left},
        *,
    },
    Folder,
    disk::{given, wait},
    refusal,
};
use crate::{
    files::{File, Whole},
    waiting::Wish,
    web::points,
};
use api::{
    ThreadId, Time,
    composer::{Input, Named, Value},
    messages::{Attachment, Kind},
};
use serde_json::{Map, Value as Any, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

const FROM: u64 = 1;
/// How long a word may be only in the window, in seconds.
const SOON: f64 = 5.0;

/// Numbers that look random, the same ones each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % count
    }
}

/// What a core sends to one device, in its order.
enum Said {
    Record(Box<Record>),
    Answer(Letter, Box<PutAnswer>),
    Refusal(Letter),
}

struct Device {
    folder: Rc<Folder>,
    /// What the window before this one left there is still to be read.
    left: Option<Left>,
    /// What the disk has yet to take, for as long as it is slow, or takes nothing.
    keeps: Vec<Keep>,
    disk: Disk,
    /// Since when the disk does not have all that it was given.
    behind: Option<f64>,
    drafts: Drafts,
    said: VecDeque<Said>,
    /// What was asked of a core that starts: it hears of it before all that comes after.
    held: Vec<(Letter, PutParams)>,
    /// Nothing goes to the core or comes from it until the device joins again.
    is_cut: bool,
    now: f64,
}

struct Core {
    record: Record,
    /// What each prompt that started says.
    begun: Vec<(String, Vec<u32>)>,
    /// The prompts that were taken out of its queue.
    out: HashSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Disk {
    Takes,
    Slow,
    Fails,
}

/// What becomes of what a device writes down.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Goes,
    Waits,
    Refused,
    /// The core is there, and has no time for it.
    Busy,
    Away,
}

struct World {
    /// Two conversations, and what the core has of each.
    shown: [Shown; 2],
    cores: [Core; 2],
    devices: Vec<Device>,
    /// When each word was written or erased the last time, and on which device.
    when: HashMap<u32, (usize, f64)>,
    erased: HashSet<u32>,
    /// The same, with every device that did.
    erasers: HashSet<(u32, usize)>,
    /// Those that may be lost, there twice or back: the window was killed just then, or what became of them is not known.
    doubt: HashSet<u32>,
    /// Those that may be there twice or back, and are never lost: the disk was behind when the window was killed.
    stale: HashSet<u32>,
    /// Those of a message that waited and was taken back to be changed.
    changed: HashSet<u32>,
    /// The prompts that nobody wants any more: who deleted each, and when. Not those that another device has yet to send.
    dropped: HashMap<String, (usize, f64)>,
    /// Whether the conversation is free: the first prompt that is put there starts before the core answers.
    is_free: bool,
    /// Everything that happened, for whoever reads why it failed.
    story: Vec<String>,
}

/// The words of a text, each a number.
fn words(text: &str) -> Vec<u32> {
    text.split(['<', '>']).filter_map(|word| word.parse().ok()).collect()
}

/// The number of a file or a pin. The letters after it say who made it lighter.
fn word(name: &str) -> Option<u32> {
    name.trim_end_matches(char::is_alphabetic).parse().ok()
}

/// The files and the pins that go with it have such a number too.
fn all(text: &str, files: &[Named], more: &Map<String, Any>) -> Vec<u32> {
    let names = files
        .iter()
        .map(|file| file.name.clone().unwrap_or_else(|| file.asset_id.clone()))
        .chain(points::read(more).into_iter().map(|pin| pin.id));
    words(text).into_iter().chain(names.filter_map(|name| word(&name))).collect()
}

fn of(item: &Queued) -> Vec<u32> {
    all(&item.text, &item.attachments, &item.more)
}

/// The number of a file that the core has, or that waits for it.
fn of_file(file: &File) -> u32 {
    let waits = file.waiting(None).map(|waits| waits.name);
    let known = || file.named().map(|named| named.name.unwrap_or(named.asset_id));
    word(&waits.or_else(known).unwrap()).unwrap()
}

/// What is in the box, without what waits.
fn here(written: &Written) -> HashSet<u32> {
    let pins = written.points.all().iter().map(|pin| pin.id.parse().unwrap());
    words(&written.text).into_iter().chain(pins).chain(written.files.iter().map(of_file)).collect()
}

/// The same, with what waits.
fn all_here(written: &Written) -> HashSet<u32> {
    let waits = written.queued.iter().chain(&written.leaving).flat_map(of);
    here(written).into_iter().chain(waits).collect()
}

/// All of a file that the core is given now.
fn whole(name: String) -> Attachment {
    Attachment { kind: Kind::File, mime_type: "text/plain".into(), data: "AAAA".into(), name: Some(name) }
}

fn file(number: u32) -> File {
    let (asset_id, mime_type) = (number.to_string(), "text/plain".into());
    File::known(Named { asset_id, kind: Kind::File, mime_type, name: None })
}

pub(super) fn pin(number: u32) -> Vec<api::references::PreviewReference> {
    let bounds = json!({ "x": 1, "y": 2, "width": 3, "height": 4 });
    let design = json!({ "slug": "a", "frameId": "b", "pinId": "c" });
    let id = number.to_string();
    points::given(&[json!({ "id": id, "url": "", "selector": "", "text": "", "bounds": bounds, "design": design })])
}

impl Device {
    /// What the window before this one left is still to be read.
    fn opens(&mut self) {
        self.drafts = Drafts::default();
        self.keeps.clear();
        self.left = Some(self.drafts.left());
        // Nothing is written there before that.
        self.behind = Some(self.now);
    }

    fn reads(&mut self) {
        if let Some(left) = self.left.take() {
            self.folder.gives(left, &mut self.drafts);
        }
    }

    fn holds(&mut self, now: f64, is_away: bool) {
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
    fn writes(&mut self) {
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
    fn gives(&mut self, shown: Shown) -> Option<u32> {
        let written = self.drafts.of(shown);
        let file = written.files.iter().chain(&written.owed).find(|file| file.waiting(None).is_some())?;
        let (number, bytes, name, word) = (file.number, file.bytes(), file.waiting(None)?.name, of_file(file));
        let named = Named { asset_id: name, kind: Kind::File, mime_type: "text/plain".into(), name: None };
        written.settles(number, Some((named, bytes)));
        written.typed(0.0);
        Some(word)
    }

    /// What the core was given and did not say that it took is to be given again.
    fn waits(&mut self, shown: Shown) {
        for file in &mut self.drafts.of(shown).files {
            if let Some((_, _, whole)) = file.gives() {
                file.wait(Whole { file: whole, bytes: None });
            }
        }
    }
}

impl Core {
    fn changes(&mut self) {
        self.record.revision += 1;
        self.record.updated_at.0 += 1;
    }

    fn put(&mut self, asked: PutParams) -> PutAnswer {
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

impl World {
    fn new(count: usize, tabs: bool) -> Self {
        let shown = [(); 2].map(|()| Shown::Thread(ThreadId::new()));
        let record = |shown| Record {
            key: key(shown).unwrap(),
            revision: 0,
            updated_at: Time(0),
            value: None,
            private_mode: None,
        };
        let folder = || Rc::new(Folder::new());
        let one = folder();
        let device = |_| {
            let folder = if tabs { one.clone() } else { folder() };
            Device {
                left: None,
                keeps: Vec::new(),
                disk: Disk::Takes,
                behind: None,
                drafts: Drafts::default(),
                folder,
                said: VecDeque::new(),
                held: Vec::new(),
                is_cut: false,
                now: 0.0,
            }
        };
        let mut world = Self {
            shown,
            cores: shown.map(|shown| Core { record: record(shown), begun: Vec::new(), out: HashSet::new() }),
            devices: (0..count).map(device).collect(),
            when: HashMap::new(),
            erased: HashSet::new(),
            erasers: HashSet::new(),
            doubt: HashSet::new(),
            stale: HashSet::new(),
            changed: HashSet::new(),
            dropped: HashMap::new(),
            is_free: false,
            story: Vec::new(),
        };
        (0..count).for_each(|at| world.joins(at));
        world
    }

    /// Nobody will know whether the core has what is on its way to it.
    fn doubts(&mut self, at: usize) {
        let device = &mut self.devices[at];
        if device.said.iter().any(|said| matches!(said, Said::Answer(..))) || !device.held.is_empty() {
            for shown in self.shown {
                self.stale.extend(device.drafts.of(shown).leaving.iter().flat_map(of));
            }
        }
    }

    /// What this device did since then may not be on its disk yet.
    fn unwritten(&self, at: usize) -> f64 {
        let Device { behind, now, .. } = self.devices[at];
        behind.unwrap_or(now).min(now) - SOON
    }

    /// What was changed before the disk was read, and what the disk has of the same, are kept both.
    fn unread(&mut self, at: usize) {
        if self.devices[at].left.is_some() {
            for shown in self.shown {
                self.stale.extend(here(self.devices[at].drafts.of(shown)));
            }
        }
    }

    /// Another tab reads what is on the disk they share, before that has what was just deleted there.
    fn reads(&mut self, at: usize) {
        let since: Vec<_> = (0..self.devices.len()).map(|by| self.unwritten(by)).collect();
        self.dropped.retain(|_, (by, when)| *by == at || *when < since[*by]);
        self.unread(at);
        self.devices[at].reads();
        // A core that lost all it had, and counted up to the same number since, has another text by that number. Nothing
        // but its date tells so, and what goes to it does not have that.
        for (shown, core) in self.shown.into_iter().zip(&self.cores) {
            let written = self.devices[at].drafts.of(shown);
            // The window was killed before the disk knew that one began: the core may refuse that before it says so.
            let began = |item: &&Queued| core.begun.iter().any(|(id, _)| *id == item.id);
            self.stale.extend(written.leaving.iter().filter(began).flat_map(of));
            // It may take as new what went before the disk was read, and is by now with what that had.
            if written.sent.is_some() && written.base.as_ref().is_some_and(|base| base.revision > core.record.revision)
            {
                self.stale.extend(here(written));
                // The core may count up to the same number with it, and what waits in it is then as if known here.
                self.doubt.extend(written.leaving.iter().flat_map(of));
            }
            let Some(base) = &written.base else { continue };
            if base.revision == core.record.revision && base.updated_at != core.record.updated_at {
                let has = core.record.value.iter().map(|value| &value.input);
                self.doubt.extend(has.flat_map(|has| all(&has.text, &has.attachments, &has.more)));
            }
        }
    }

    /// The device is connected again. The answers that were on their way to it are lost, and what waited for the core goes
    /// first.
    fn joins(&mut self, at: usize) {
        if self.devices[at].said.iter().any(|said| matches!(said, Said::Answer(..))) {
            self.doubts(at);
        }
        let device = &mut self.devices[at];
        device.is_cut = false;
        for said in std::mem::take(&mut device.said) {
            if let Said::Answer(letter, _) | Said::Refusal(letter) = said {
                device.drafts.kept(letter, Err(link::away()));
            }
        }
        device.drafts.again();
        for (letter, asked) in std::mem::take(&mut device.held) {
            self.answers(at, letter, asked);
        }
        let device = &mut self.devices[at];
        for (shown, core) in self.shown.into_iter().zip(&self.cores) {
            if device.drafts.missing(shown).is_some() {
                device.said.push_back(Said::Record(Box::new(core.record.clone())));
            }
        }
    }

    fn answers(&mut self, at: usize, letter: Letter, asked: PutParams) {
        let on = usize::from(letter.0 == self.shown[1]);
        let mut answer = self.cores[on].put(asked);
        if answer.accepted {
            if self.is_free && self.starts(on) {
                answer.record = self.cores[on].record.clone();
            }
            self.tells(on, Some(at));
            // What was left is still to be read, and is by now of a box that went on without it: both may say the same.
            if self.devices[at].left.is_some() {
                self.stale.extend(self.when.keys());
            }
        }
        self.devices[at].said.push_back(Said::Answer(letter, Box::new(answer)));
    }

    fn tells(&mut self, on: usize, but: Option<usize>) {
        for (at, device) in self.devices.iter_mut().enumerate() {
            if but != Some(at) && device.held.is_empty() {
                device.said.push_back(Said::Record(Box::new(self.cores[on].record.clone())));
            }
        }
    }

    /// Time passes, and what is due goes.
    fn writes_down(&mut self, at: usize, way: Way) {
        if way == Way::Away {
            self.doubts(at);
        }
        let device = &mut self.devices[at];
        device.now += 1.0;
        // The window knows of it once it is told so: nothing leaves from then on.
        if device.is_cut {
            self.shown.into_iter().for_each(|shown| device.waits(shown));
            device.drafts.stays(device.now);
            return device.holds(device.now, true);
        }
        // The disk learns of it a little later.
        let given = self.shown.into_iter().filter(|_| way == Way::Goes).find_map(|shown| device.gives(shown));
        self.when.extend(given.map(|word| (word, (at, device.now))));
        device.is_cut = way == Way::Away;
        // A story is the same each time, whichever box comes first there.
        let mut due = device.drafts.due(device.now).0;
        due.sort_by_key(|(letter, _)| letter.0 == self.shown[1]);
        for (letter, asked) in due {
            let device = &mut self.devices[at];
            match way {
                _ if !device.held.is_empty() => device.held.push((letter, asked)),
                Way::Goes => self.answers(at, letter, asked),
                Way::Waits => {
                    // Nothing comes from a core that is not there.
                    device.said.retain(|said| !matches!(said, Said::Record(..)));
                    device.held.push((letter, asked));
                }
                Way::Refused => device.said.push_back(Said::Refusal(letter)),
                Way::Busy => {
                    device.drafts.kept(letter, Err(Problem { code: code::UNAVAILABLE, ..refusal("busy") }));
                    device.drafts.retry();
                }
                Way::Away => {
                    let why = link::away();
                    device.drafts.kept(letter, Err(why));
                }
            }
        }
        let device = &mut self.devices[at];
        device.holds(device.now, device.is_cut);
    }

    fn hears(&mut self, at: usize) -> bool {
        let device = &mut self.devices[at];
        match device.said.pop_front_if(|_| !device.is_cut) {
            Some(Said::Record(record)) => device.drafts.hear(*record),
            Some(Said::Answer(letter, answer)) => drop(device.drafts.kept(letter, Ok(*answer))),
            Some(Said::Refusal(letter)) => {
                let had = all_here(device.drafts.of(letter.0));
                device.drafts.kept(letter, Err(refusal("too much")));
                // What comes back in the box takes the place of what was changed there, which waits again.
                let here = all_here(device.drafts.of(letter.0));
                let now = device.now;
                self.are_back(at, here.into_iter().filter(|word| !had.contains(word)).collect(), now);
            }
            None => return false,
        }
        true
    }

    fn begins(&mut self, on: usize) {
        if self.starts(on) {
            self.tells(on, None);
        }
    }

    /// The first prompt that waits starts, if there is one.
    fn starts(&mut self, on: usize) -> bool {
        let core = &mut self.cores[on];
        let Some(Value { input: Input { queued, .. }, .. }) = &mut core.record.value else { return false };
        let waits = !queued.is_empty();
        if waits {
            let item = queued.remove(0);
            // Who took it back did so before the core knew, maybe in a window whose disk is still to be read.
            let waits = |device: &mut Device| {
                let is_read = device.left.is_none();
                let written = device.drafts.of(self.shown[on]);
                is_read && written.queued.iter().chain(&written.leaving).any(|one| one.id == item.id)
            };
            if !self.devices.iter_mut().all(waits) {
                self.stale.extend(of(&item));
            }
            core.begun.push((item.id.clone(), of(&item)));
            core.changes();
        }
        waits
    }

    /// What was erased here is in a message that waits again.
    fn are_back(&mut self, at: usize, words: Vec<u32>, now: f64) {
        for word in words {
            // Another device may have deleted it since, with a message that it went with.
            self.when.insert(word, (at, now));
            self.erasers.remove(&(word, at));
            if self.erasers.iter().all(|(one, _)| *one != word) {
                self.erased.remove(&word);
            }
        }
    }

    /// The window goes, `killed` or not, and another one opens.
    fn opens_again(&mut self, at: usize, killed: bool, late: bool) {
        self.doubts(at);
        self.unread(at);
        let has = self.unwritten(at);
        let device = &mut self.devices[at];
        if !killed {
            device.drafts.leave();
            device.drafts.writes_again();
            device.holds(f64::MAX, true);
            // It waits for a disk that is slow.
            device.writes();
        }
        if killed || device.disk == Disk::Fails {
            let is_new = |(_, (by, when)): &(&u32, &(usize, f64))| *by == at && *when >= has;
            self.doubt.extend(self.when.iter().filter(is_new).map(|(word, _)| word));
            if device.behind.is_some() {
                self.stale.extend(self.when.keys());
            }
            self.dropped.retain(|_, (by, when)| *by != at || *when < has);
        }
        device.held.clear();
        device.said.clear();
        device.opens();
        if !late {
            self.reads(at);
            self.devices[at].behind = None;
        }
        self.joins(at);
    }

    fn does(&mut self, dice: &mut Dice, last: &mut u32) {
        let (at, what) = (dice.below(self.devices.len() as u64) as usize, dice.below(53));
        let on = usize::from(dice.below(5) == 0);
        self.is_free = dice.below(4) == 0;
        let shown = self.shown[on];
        let (now, is_cut) = (self.devices[at].now, self.devices[at].is_cut);
        let mut sent = Vec::new();
        let written = self.devices[at].drafts.of(shown);
        let story = match what {
            0..9 => {
                *last += 1;
                written.text.push_str(&format!("<{last}>"));
                written.typed(now);
                self.when.insert(*last, (at, now));
                "writes"
            }
            9..11 => {
                if let Some(word) = words(&written.text).pop()
                    && let Some(place) = written.text.rfind('<')
                {
                    written.text.truncate(place);
                    written.typed(now);
                    self.when.insert(word, (at, now));
                    self.erased.insert(word);
                    self.erasers.insert((word, at));
                    // One sent before may have the others too in what is still to be read: then both are there.
                    if self.devices[at].left.is_some() {
                        self.stale.extend(here(self.devices[at].drafts.of(shown)));
                    }
                }
                "erases a word"
            }
            11 => {
                if written.is_ready() || is_cut && written.can_wait() {
                    let item = written.leave();
                    sent = of(&item);
                    written.send(item, false);
                }
                "sends"
            }
            12..18 => {
                self.writes_down(at, Way::Goes);
                "writes down"
            }
            18 => {
                self.writes_down(at, Way::Waits);
                "waits for a core that starts"
            }
            19 => {
                self.writes_down(at, Way::Refused);
                "is refused"
            }
            20 => {
                self.writes_down(at, Way::Away);
                "is away"
            }
            21..27 => {
                self.hears(at);
                "hears"
            }
            27 => {
                self.begins(on);
                "sees a prompt start"
            }
            28..30 => {
                self.joins(at);
                "joins again"
            }
            30 => {
                self.opens_again(at, false, on == 1);
                "opens again"
            }
            31 => {
                self.opens_again(at, true, on == 1);
                "is killed"
            }
            32 | 33 => {
                *last += 1;
                written.files.push(match dice.below(2) {
                    _ if is_cut => given(&last.to_string()),
                    0 => file(*last),
                    _ => {
                        let mut file = File::coming(last.to_string(), false);
                        file.comes(whole(last.to_string()), false);
                        file
                    }
                });
                written.typed(now);
                self.when.insert(*last, (at, now));
                "gives a file"
            }
            34 => {
                if let Some(file) = written.files.first() {
                    let (number, name) = (file.number, of_file(file));
                    written.take_out(number, 0);
                    self.when.insert(name, (at, now));
                    self.erased.insert(name);
                    self.erasers.insert((name, at));
                }
                "takes a file out"
            }
            35 | 36 => {
                *last += 1;
                let text = written.text.clone();
                written.points.follow(&text);
                written.points.before(pin(*last), &text);
                written.typed(now);
                self.when.insert(*last, (at, now));
                "puts a pin"
            }
            37 => {
                if let Some(pin) = written.points.all().first().map(|pin| pin.id.clone()) {
                    written.points.unpin(&pin);
                    written.typed(now);
                    self.when.insert(pin.parse().unwrap(), (at, now));
                    self.erased.insert(pin.parse().unwrap());
                    self.erasers.insert((pin.parse().unwrap(), at));
                }
                "takes a pin out"
            }
            38 => {
                // Those that started, or may have, are there twice: the core did not say so yet.
                let begun = |item: &&Queued| self.cores[on].begun.iter().any(|(id, _)| *id == item.id);
                let waits = written.queued.iter().chain(&written.leaving);
                self.stale.extend(waits.filter(begun).flat_map(of));
                let had = all_here(written);
                written.cancel();
                let new = all_here(written).into_iter().filter(|word| !had.contains(word)).collect();
                self.are_back(at, new, now);
                "takes back what waits"
            }
            39 => {
                // The box of one that is alone, and knows all that the core has of it.
                let knows = written.base.as_ref().is_some_and(|base| base.revision == self.cores[on].record.revision);
                if self.devices.len() == 1 && knows && self.devices[at].held.is_empty() {
                    let core = &mut self.cores[on];
                    let updated_at = Time(core.record.updated_at.0 + 1);
                    core.record = Record { revision: 0, updated_at, value: None, ..core.record.clone() };
                    let is_late = self.devices[at].left.is_some();
                    let written = self.devices[at].drafts.of(shown);
                    // The disk is still to be read and has it too, and nothing is left that both began with.
                    if is_late {
                        self.stale.extend(here(written));
                    }
                    // What waited there may have started, for all that is known of it.
                    self.stale.extend(written.queued.iter().chain(&written.leaving).flat_map(of));
                    self.joins(at);
                    while self.hears(at) {}
                    // All that is in the box is only here now.
                    let written = self.devices[at].drafts.of(shown);
                    let knows = written.base.as_ref().is_none_or(|base| base.revision == 0);
                    let words = written.value(shown).map(|value| value.input).map_or_else(Vec::new, |here| {
                        let waits = here.queued.iter().flat_map(of);
                        all(&here.text, &here.attachments, &here.more).into_iter().chain(waits).collect()
                    });
                    if knows {
                        self.when.extend(words.into_iter().map(|word| (word, (at, now))));
                    } else {
                        // It learns of it as it writes. Should what it was to write be erased first, it is as the core had it.
                        self.doubt.extend(words);
                    }
                }
                "is forgotten by the core"
            }
            48 => {
                self.writes_down(at, Way::Busy);
                "finds the core busy"
            }
            40 | 41 => {
                self.reads(at);
                "has read what was left"
            }
            42 | 43 => {
                let device = &mut self.devices[at];
                device.disk = Disk::Takes;
                device.writes();
                "has a disk that works"
            }
            44 => {
                self.devices[at].disk = Disk::Slow;
                "has a slow disk"
            }
            45 => {
                self.devices[at].disk = Disk::Fails;
                "has a full disk"
            }
            46 | 47 => {
                let first = written.leaving.first().or(written.queued.first()).cloned();
                if let Some(item) = first {
                    written.grant(Wish::Drop(item.id.clone()));
                    let is_here = written.queued.iter().chain(&written.leaving).any(|one| one.id == item.id);
                    let is_begun = self.cores[on].begun.iter().any(|(id, _)| *id == item.id);
                    for word in of(&item).into_iter().filter(|_| !is_here) {
                        self.when.insert(word, (at, now));
                        self.erased.insert(word);
                        self.erasers.insert((word, at));
                        if is_begun {
                            self.stale.insert(word);
                        }
                    }
                    let has = |device: &mut Device| {
                        let leaving = &device.drafts.of(shown).leaving;
                        device.left.is_some() || leaving.iter().any(|one| one.id == item.id)
                    };
                    if !is_here && !is_begun && !self.devices.iter_mut().any(has) {
                        self.dropped.insert(item.id, (at, now));
                    }
                }
                "drops one that waits"
            }
            49 | 50 => {
                let waits: Vec<_> = written.queued.iter().chain(&written.leaving).cloned().collect();
                if !waits.is_empty() {
                    let item = &waits[dice.below(waits.len() as u64) as usize];
                    let had = all_here(written);
                    written.grant(Wish::Change(item.id.clone()));
                    // The one that was changed before waits again.
                    let new = all_here(written).into_iter().filter(|word| !had.contains(word)).collect();
                    self.changed.extend(of(item));
                    if self.cores[on].begun.iter().any(|(id, _)| *id == item.id) {
                        self.stale.extend(of(item));
                    }
                    self.are_back(at, new, now);
                }
                "takes one back to change it"
            }
            51 | 52 => {
                if let Some(Instead::Waiting(waited)) = &written.instead {
                    let id = waited.item.id.clone();
                    let had = here(written);
                    let ids: HashSet<_> =
                        written.queued.iter().chain(&written.leaving).map(|item| item.id.clone()).collect();
                    written.let_go();
                    let is_it = |item: &Queued| item.id == id;
                    assert!(written.queued.iter().chain(&written.leaving).any(is_it), "what was changed waits no more");
                    // It may wait already, from another device.
                    let mut waits: Vec<_> = written.queued.iter().chain(&written.leaving).collect();
                    let new = waits.iter().position(|item| !ids.contains(&item.id));
                    new.into_iter().for_each(|at| waits = vec![waits[at]]);
                    let again: Vec<_> = waits.into_iter().flat_map(of).collect();
                    // What was changed here is as it was. What is gone since from another device is not back.
                    for word in had.iter().filter(|word| !again.contains(word)) {
                        self.when.insert(*word, (at, now));
                        self.erased.insert(*word);
                        self.erasers.insert((*word, at));
                    }
                    self.are_back(at, again.into_iter().filter(|word| !had.contains(word)).collect(), now);
                }
                "leaves it as it was"
            }
            _ => {
                if let Some(file) = written.files.first_mut().filter(|file| file.waiting(None).is_none()) {
                    // The core takes it later.
                    let name = format!("{}{}", file.named().unwrap().asset_id, ['a', 'b'][at]);
                    file.lightens(Some(whole(name)));
                    written.typed(now);
                }
                "makes a file lighter"
            }
        };
        // The person may go on with what the core has, or erase what was sent, before the box says so.
        if self.devices[at].left.is_some() {
            self.stale.extend(self.erased.iter().chain(&sent));
        }
        let Device { now, behind, .. } = self.devices[at];
        let behind = behind.map(|since| format!(", the disk behind since {since}")).unwrap_or_default();
        let written = self.devices[at].drafts.of(shown);
        let leaving: Vec<_> = written.leaving.iter().map(of).collect();
        let input = |input: &Input| all(&input.text, &input.attachments, &input.more);
        let here = written.value(shown).map(|value| input(&value.input)).unwrap_or_default();
        let core = self.cores[on].record.value.as_ref().map(|value| &value.input);
        let core = core.map(|core| (input(core), core.queued.iter().map(of).collect::<Vec<_>>()));
        self.story.push(format!(
            "{at}.{on} {now}{behind} {story}: {:?} {here:?} {leaving:?}, the core has {core:?}",
            written.text
        ));
    }

    /// Everybody is there and nobody writes, until nothing is on its way.
    fn rests(&mut self) -> bool {
        self.is_free = false;
        for at in 0..self.devices.len() {
            self.devices[at].disk = Disk::Takes;
            self.devices[at].writes();
            self.reads(at);
            while self.hears(at) {}
            self.joins(at);
            for shown in self.shown {
                while self.devices[at].gives(shown).is_some() {}
            }
        }
        let count = |world: &Self| world.cores.iter().map(|core| core.record.revision).sum::<u64>();
        (0..100).any(|_| {
            let mut rests = true;
            for at in 0..self.devices.len() {
                let before = count(self);
                self.writes_down(at, Way::Goes);
                while self.hears(at) {
                    rests = false;
                }
                rests &= before == count(self);
            }
            rests
        })
    }

    /// What is wrong in the end, `last` being the last word that was written.
    fn wrong(&mut self, last: u32) -> Vec<String> {
        if !self.rests() {
            return vec!["the devices never agree".into()];
        }
        let mut has = Vec::new();
        for core in &self.cores {
            has.extend(core.begun.iter().flat_map(|(_, words)| words));
            has.extend(core.record.value.iter().flat_map(|value| &value.input.queued).flat_map(of));
        }
        // One that was erased as a message was changed is there again once that waits as it was, and only there.
        self.changed.retain(|word| has.contains(word));
        let boxes = self.cores.iter().filter_map(|core| Some(&core.record.value.as_ref()?.input));
        let boxes: Vec<_> = boxes.flat_map(|input| all(&input.text, &input.attachments, &input.more)).collect();
        self.changed.retain(|word| !boxes.contains(word));
        has.extend(boxes);
        let mut wrong = Vec::new();
        for word in (1..=last).filter(|word| !self.doubt.contains(word)) {
            let count = has.iter().filter(|one| **one == word).count();
            let is_erased = self.erased.contains(&word);
            if count == 0 && !is_erased {
                wrong.push(format!("<{word}> is lost"));
            }
            // What two of them went on with may be there for each.
            let is_alone = self.devices.len() == 1 && !self.stale.contains(&word);
            if is_alone && count > usize::from(!is_erased || self.changed.contains(&word)) {
                wrong.push(format!("<{word}> is there {count} times, erased: {is_erased}"));
            }
        }
        let waits = self.cores.iter().filter_map(|core| Some(&core.record.value.as_ref()?.input.queued)).flatten();
        let waits = waits.filter(|item| self.dropped.contains_key(&item.id));
        wrong.extend(waits.map(|item| format!("{:?} was deleted, and waits", of(item))));
        let mut ids = HashSet::new();
        if self.cores.iter().flat_map(|core| &core.begun).any(|(id, _)| !ids.insert(id)) {
            wrong.push("one started twice".into());
        }
        for device in &mut self.devices {
            device.holds(f64::MAX, false);
        }
        for device in &mut self.devices {
            for shown in self.shown {
                let written = device.drafts.of(shown);
                if written.changed() {
                    wrong.push(format!("one shows {:?}, which the core does not have", written.text));
                }
            }
            if device.folder.has_some() {
                wrong.push("the disk has something that the core has".into());
            }
        }
        wrong
    }
}

/// The shortest stories that go wrong say the most. The devices are `tabs` of one browser, or have a disk each.
fn lives(count: usize, tabs: bool) {
    let mut told: Vec<String> = Vec::new();
    let stories = [20, 40, 80, 160].into_iter().flat_map(|steps| (FROM..=FROM + 149).map(move |seed| (steps, seed)));
    for (steps, seed) in stories {
        let (mut dice, mut world, mut last) =
            (Dice(u64::wrapping_mul(seed, 0x9e37_79b9_7f4a_7c15)), World::new(count, tabs), 0);
        for _ in 0..steps {
            world.does(&mut dice, &mut last);
        }
        let wrong = world.wrong(last);
        if !wrong.is_empty() && told.len() < 3 {
            told.push(format!("seed {seed}, {count} devices, tabs: {tabs}: {wrong:#?}\n{}", world.story.join("\n")));
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n\n"));
}

#[test]
fn no_word_is_lost_whatever_the_core_does() {
    lives(1, false);
}

#[test]
fn no_word_of_two_devices_is_lost() {
    lives(2, false);
}

#[test]
fn no_word_of_two_tabs_is_lost() {
    lives(2, true);
}
