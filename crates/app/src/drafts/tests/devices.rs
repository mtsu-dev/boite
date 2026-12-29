//! People who write for a long time on one or two devices, over a core that is away, slow, refuses, and starts prompts: no
//! word, file or pin is ever lost, no prompt starts twice, and with one device nothing is there twice or comes back.

use super::{super::*, Folder, refusal};
use crate::{files::File, waiting::Wish, web::points};
use api::{
    ThreadId, Time,
    composer::{Input, Named, Value},
    messages::{Attachment, Kind},
};
use serde_json::{Map, Value as Any, json};
use std::collections::{HashMap, HashSet, VecDeque};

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
    folder: Folder,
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

/// What becomes of what a device writes down.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Goes,
    Waits,
    Refused,
    Away,
}

struct World {
    shown: Shown,
    core: Core,
    devices: Vec<Device>,
    /// When each word was written or erased the last time, and on which device.
    when: HashMap<u32, (usize, f64)>,
    erased: HashSet<u32>,
    /// Those that may be lost, there twice or back: the window was killed just then, or what became of them is not known.
    doubt: HashSet<u32>,
    /// The prompts that a person took back, or has back in the box.
    returned: HashSet<String>,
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
    let names = files.iter().map(|file| file.asset_id.clone()).chain(points::read(more).into_iter().map(|pin| pin.id));
    words(text).into_iter().chain(names.filter_map(|name| word(&name))).collect()
}

fn of(item: &Queued) -> Vec<u32> {
    all(&item.text, &item.attachments, &item.more)
}

fn file(number: u32) -> File {
    let (asset_id, mime_type) = (number.to_string(), "text/plain".into());
    File::known(Named { asset_id, kind: Kind::File, mime_type, name: None })
}

fn pin(number: u32) -> Vec<api::references::PreviewReference> {
    let bounds = json!({ "x": 1, "y": 2, "width": 3, "height": 4 });
    let design = json!({ "slug": "a", "frameId": "b", "pinId": "c" });
    let id = number.to_string();
    points::given(&[json!({ "id": id, "url": "", "selector": "", "text": "", "bounds": bounds, "design": design })])
}

impl Core {
    fn put(&mut self, asked: PutParams) -> PutAnswer {
        if asked.expected_revision != self.record.revision {
            return PutAnswer { accepted: false, record: self.record.clone() };
        }
        let mut value = asked.value;
        let waited = self.record.value.as_ref().map_or_else(Vec::new, |value| value.input.queued.clone());
        let has = |queued: &[Queued], id: &str| queued.iter().any(|item| item.id == id);
        if value.is_none() && self.record.value.is_none() {
            return PutAnswer { accepted: true, record: self.record.clone() };
        }
        if let Some(value) = &mut value {
            let is_back = |item: &Queued| {
                self.out.contains(&item.id) && asked.unheard.contains(&item.id) && !has(&waited, &item.id)
            };
            value.input.queued.retain(|item| self.begun.iter().all(|(id, _)| *id != item.id) && !is_back(item));
        }
        let stays = value.as_ref().map_or(&[][..], |value| &value.input.queued);
        self.out.extend(waited.iter().filter(|item| !has(stays, &item.id)).map(|item| item.id.clone()));
        self.record.revision += 1;
        self.record.value = value;
        PutAnswer { accepted: true, record: self.record.clone() }
    }
}

impl World {
    fn new(count: usize) -> Self {
        let shown = Shown::Thread(ThreadId::new());
        let record =
            Record { key: key(shown).unwrap(), revision: 0, updated_at: Time(0), value: None, private_mode: None };
        let device = |_| {
            let folder = Folder::new();
            Device {
                drafts: Drafts::new(&folder.0),
                folder,
                said: VecDeque::new(),
                held: Vec::new(),
                is_cut: false,
                now: 0.0,
            }
        };
        let mut world = Self {
            shown,
            core: Core { record, begun: Vec::new(), out: HashSet::new() },
            devices: (0..count).map(device).collect(),
            when: HashMap::new(),
            erased: HashSet::new(),
            doubt: HashSet::new(),
            returned: HashSet::new(),
            story: Vec::new(),
        };
        (0..count).for_each(|at| world.joins(at));
        world
    }

    /// The device is connected again. The answers that were on their way to it are lost, and what waited for the core goes
    /// first.
    fn joins(&mut self, at: usize) {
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
        if device.drafts.missing(self.shown).is_some() {
            device.said.push_back(Said::Record(Box::new(self.core.record.clone())));
        }
    }

    fn answers(&mut self, at: usize, letter: Letter, asked: PutParams) {
        let answer = self.core.put(asked);
        if answer.accepted {
            self.tells(Some(at));
        }
        self.devices[at].said.push_back(Said::Answer(letter, Box::new(answer)));
    }

    fn tells(&mut self, but: Option<usize>) {
        for (at, device) in self.devices.iter_mut().enumerate() {
            if but != Some(at) && device.held.is_empty() {
                device.said.push_back(Said::Record(Box::new(self.core.record.clone())));
            }
        }
    }

    /// Time passes, and what is due goes.
    fn writes_down(&mut self, at: usize, way: Way) {
        let device = &mut self.devices[at];
        device.now += 1.0;
        device.is_cut |= way == Way::Away;
        let way = if device.is_cut { Way::Away } else { way };
        for (letter, asked) in device.drafts.due(device.now).0 {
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
                Way::Away => {
                    device.drafts.kept(letter, Err(link::away()));
                }
            }
        }
    }

    fn hears(&mut self, at: usize) -> bool {
        let device = &mut self.devices[at];
        match device.said.pop_front_if(|_| !device.is_cut) {
            Some(Said::Record(record)) => device.drafts.hear(*record),
            Some(Said::Answer(letter, answer)) => drop(device.drafts.kept(letter, Ok(*answer))),
            Some(Said::Refusal(letter)) => {
                let before = device.drafts.of(self.shown).leaving.clone();
                device.drafts.kept(letter, Err(refusal("too much")));
                if device.drafts.of(self.shown).leaving.is_empty() {
                    self.returned.extend(before.into_iter().map(|item| item.id));
                    self.doubts();
                }
            }
            None => return false,
        }
        true
    }

    /// Those of them that started all the same, before the core heard of it, may be there twice.
    fn doubts(&mut self) {
        let is_back = |(id, _): &&(String, Vec<u32>)| self.returned.contains(id);
        self.doubt.extend(self.core.begun.iter().filter(is_back).flat_map(|(_, words)| words));
    }

    /// The first prompt that waits starts.
    fn begins(&mut self) {
        let Some(Value { input: Input { queued, .. }, .. }) = &mut self.core.record.value else { return };
        if !queued.is_empty() {
            let item = queued.remove(0);
            self.core.begun.push((item.id.clone(), of(&item)));
            self.core.record.revision += 1;
            self.doubts();
            self.tells(None);
        }
    }

    /// The window goes, `killed` or not, and another one opens.
    fn opens_again(&mut self, at: usize, killed: bool) {
        let device = &mut self.devices[at];
        if killed {
            let is_new = |(_, (by, when)): &(&u32, &(usize, f64))| *by == at && device.now - when < SOON;
            self.doubt.extend(self.when.iter().filter(is_new).map(|(word, _)| word));
        } else {
            device.drafts.leave();
        }
        device.held.clear();
        device.said.clear();
        device.drafts = Drafts::new(&device.folder.0);
        self.joins(at);
    }

    fn does(&mut self, dice: &mut Dice, last: &mut u32) {
        let (at, what) = (dice.below(self.devices.len() as u64) as usize, dice.below(44));
        let now = self.devices[at].now;
        let written = self.devices[at].drafts.of(self.shown);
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
                }
                "erases a word"
            }
            11 => {
                if written.is_ready() {
                    let item = written.leave();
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
                self.begins();
                "sees a prompt start"
            }
            28..30 => {
                self.joins(at);
                "joins again"
            }
            30 => {
                self.opens_again(at, false);
                "opens again"
            }
            31 => {
                self.opens_again(at, true);
                "is killed"
            }
            32 | 33 => {
                *last += 1;
                written.files.push(file(*last));
                written.typed(now);
                self.when.insert(*last, (at, now));
                "gives a file"
            }
            34 => {
                if let Some(file) = written.files.first() {
                    let (number, name) = (file.number, word(&file.named().unwrap().asset_id).unwrap());
                    written.take_out(number, 0);
                    self.when.insert(name, (at, now));
                    self.erased.insert(name);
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
                }
                "takes a pin out"
            }
            38 => {
                let waits = written.queued.iter().chain(&written.leaving);
                self.returned.extend(waits.map(|item| item.id.clone()));
                written.cancel();
                self.doubts();
                "takes back what waits"
            }
            42 | 43 => {
                // One of a box that is empty waits again as it was, should all of it be erased there.
                let is_changed = what == 42 && !written.is_empty();
                let waits: Vec<_> = written.queued.iter().chain(&written.leaving).cloned().collect();
                if let Some(item) = waits.last() {
                    self.returned.insert(item.id.clone());
                    if is_changed {
                        written.grant(Wish::Change(item.id.clone()));
                    } else {
                        written.grant(Wish::Drop(item.id.clone()));
                        self.erased.extend(of(item));
                    }
                    self.when.extend(of(item).into_iter().map(|word| (word, (at, now))));
                    self.doubts();
                }
                if is_changed { "takes one back" } else { "drops one" }
            }
            39 => {
                // The box of one that is alone, and knows all that the core has of it.
                let knows = written.base.as_ref().is_some_and(|base| base.revision == self.core.record.revision);
                if self.devices.len() == 1 && knows && self.devices[at].held.is_empty() {
                    self.core.record = Record { revision: 0, value: None, ..self.core.record.clone() };
                    // What waited there may have started, for all that is known of it.
                    let written = self.devices[at].drafts.of(self.shown);
                    self.doubt.extend(written.queued.iter().chain(&written.leaving).flat_map(of));
                    self.joins(at);
                    while self.hears(at) {}
                    // All that is in the box is only here now.
                    let written = self.devices[at].drafts.of(self.shown);
                    let knows = written.base.as_ref().is_none_or(|base| base.revision == 0);
                    let here = written.value(self.shown).map(|value| value.input);
                    let words = here.map(|here| all(&here.text, &here.attachments, &here.more)).unwrap_or_default();
                    if knows {
                        self.when.extend(words.into_iter().map(|word| (word, (at, now))));
                    } else {
                        // It learns of it as it writes. Should what it was to write be erased first, it is as the core had it.
                        self.doubt.extend(words);
                    }
                }
                "is forgotten by the core"
            }
            _ => {
                if let Some(file) = written.files.first_mut() {
                    let mut named = file.named().unwrap();
                    let (kind, mime_type) = (named.kind, named.mime_type.clone());
                    file.lightens(Some(Attachment { kind, mime_type, data: "AAAA".into(), name: None }));
                    let given = file.gives().unwrap();
                    named.asset_id.push(['a', 'b'][at]);
                    file.keep(named, given.1);
                    written.typed(now);
                }
                "makes a file lighter"
            }
        };
        let written = self.devices[at].drafts.of(self.shown);
        let leaving: Vec<_> = written.leaving.iter().map(of).collect();
        let input = |input: &Input| all(&input.text, &input.attachments, &input.more);
        let here = written.value(self.shown).map(|value| input(&value.input)).unwrap_or_default();
        let core = self.core.record.value.as_ref().map(|value| &value.input);
        let core = core.map(|core| (input(core), core.queued.iter().map(of).collect::<Vec<_>>()));
        self.story.push(format!("{at} {story}: {:?} {here:?} {leaving:?}, the core has {core:?}", written.text));
    }

    /// Everybody is there and nobody writes, until nothing is on its way.
    fn rests(&mut self) -> bool {
        for at in 0..self.devices.len() {
            while self.hears(at) {}
            self.joins(at);
        }
        (0..100).any(|_| {
            let mut rests = true;
            for at in 0..self.devices.len() {
                let before = self.core.record.revision;
                self.writes_down(at, Way::Goes);
                while self.hears(at) {
                    rests = false;
                }
                rests &= before == self.core.record.revision;
            }
            rests
        })
    }

    /// What is wrong in the end, `last` being the last word that was written.
    fn wrong(&mut self, last: u32) -> Vec<String> {
        if !self.rests() {
            return vec!["the devices never agree".into()];
        }
        let input = self.core.record.value.as_ref().map(|value| value.input.clone()).unwrap_or_default();
        let begun = self.core.begun.iter().flat_map(|(_, words)| words.clone());
        let here = all(&input.text, &input.attachments, &input.more);
        let all: Vec<_> = begun.chain(input.queued.iter().flat_map(of)).chain(here).collect();
        let mut wrong = Vec::new();
        for word in (1..=last).filter(|word| !self.doubt.contains(word)) {
            let count = all.iter().filter(|one| **one == word).count();
            let is_erased = self.erased.contains(&word);
            if count == 0 && !is_erased {
                wrong.push(format!("<{word}> is lost"));
            }
            if self.devices.len() == 1 && count > usize::from(!is_erased) {
                wrong.push(format!("<{word}> is there {count} times, erased: {is_erased}"));
            }
        }
        let ids: HashSet<_> = self.core.begun.iter().map(|(id, _)| id).collect();
        if ids.len() < self.core.begun.len() {
            wrong.push("one started twice".into());
        }
        if ids.iter().any(|id| self.core.out.contains(*id)) {
            wrong.push("one started that was taken out".into());
        }
        for device in &mut self.devices {
            let written = device.drafts.of(self.shown);
            if written.changed() {
                wrong.push(format!("one shows {:?}, the core has {:?}", written.text, input.text));
            }
            if device.folder.has_some() {
                wrong.push("the disk has something that the core has".into());
            }
        }
        wrong
    }
}

#[test]
fn no_word_is_lost_whatever_the_core_does() {
    // The shortest stories that go wrong say the most.
    let mut told = Vec::new();
    let stories = [20, 40, 80, 160].into_iter().flat_map(|steps| (1..=150).map(move |seed| (steps, seed)));
    for (steps, seed) in stories {
        for count in [1, 2] {
            let (mut dice, mut world, mut last) =
                (Dice(u64::wrapping_mul(seed, 0x9e37_79b9_7f4a_7c15)), World::new(count), 0);
            for _ in 0..steps {
                world.does(&mut dice, &mut last);
            }
            let wrong = world.wrong(last);
            if !wrong.is_empty() && told.len() < 5 {
                told.push(format!("seed {seed}, {count} devices: {wrong:#?}\n{}", world.story.join("\n")));
            }
        }
    }
    assert!(told.is_empty(), "{}", told.join("\n\n"));
}
