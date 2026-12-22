//! The list of the machines and devices of a group, which each machine keeps a copy of, and what two copies make.
//!
//! There is no first copy. Every entry has a count that goes up when it changes, whoever changes it, and the later
//! word on each entry stays, so machines that tell each other what they have end with the same list in any order. Two
//! things are not a matter of who spoke last. A machine or a device is let in by the signature of a machine that is in
//! already, and whoever was removed stays so: a machine comes back only by being let in anew, which its epoch counts.
//!
//! Nothing here reads a clock, a disk or the network. How this is written is shared with every version of Boite that
//! can be in a group: a field changes its name, its order or its meaning in none of them.

use crate::{
    error::{Error, Result},
    keys, token,
};
use api::{
    Time,
    devices::Role,
    none,
    rules::{Items, MachineId, Origin},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};

/// How many machines and devices a group has at most, and how many it lists with those that were removed.
pub const MACHINES: usize = 32;
pub const MACHINES_EVER: usize = 64;
pub const DEVICES: usize = 200;
pub const DEVICES_EVER: usize = 400;
/// Two machines can each add the last one at once: a list is read up to this many times those.
const OVERSHOOT: usize = 2;
/// How many addresses that pages came from a machine tells of.
pub const SERVED: usize = 4;
/// How many older pairings one device stands for.
pub const LEGACY: usize = 32;
/// The largest number that every version reads exactly.
const LARGEST: u64 = (1 << 53) - 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Roster {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "none")]
    pub name_rev: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub settings_home: Option<MachineId>,
    #[serde(default, skip_serializing_if = "none")]
    pub settings_home_rev: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub bots_home: Option<MachineId>,
    #[serde(default, skip_serializing_if = "none")]
    pub bots_home_rev: Option<u64>,
    /// The one machine that let itself in.
    pub founder: MachineId,
    #[serde(with = "listed")]
    pub cores: BTreeMap<String, Member>,
    /// Those that have a token of one machine, by that machine and their session there.
    #[serde(with = "listed")]
    pub devices: BTreeMap<String, Paired>,
    /// Those that have a key.
    #[serde(default, with = "listed", skip_serializing_if = "BTreeMap::is_empty")]
    pub device_keys: BTreeMap<String, Device>,
    /// Where pages of each machine were opened from, besides its own addresses.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub origins: BTreeMap<String, Served>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    #[serde(flatten)]
    pub card: Card,
    pub epoch: u64,
    pub admit: Admission,
    pub rev: u64,
    #[serde(default, skip_serializing_if = "is_not")]
    pub removed: bool,
}

/// What a machine says of itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub core_id: String,
    pub name: String,
    pub public_key: String,
    /// The key that is [sealed](super::seal) for, and its own signature over it.
    #[serde(rename = "box")]
    pub sealed: String,
    pub box_sig: String,
    pub addresses: Items<Origin, 8>,
    #[serde(default, skip_serializing_if = "none")]
    pub os: Option<String>,
}

/// Who let something in, and their signature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Admission {
    pub by: MachineId,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub rev: u64,
    #[serde(default, skip_serializing_if = "is_not")]
    pub removed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub public_key: String,
    pub name: String,
    pub role: Role,
    pub admit: Admission,
    pub at: Time,
    pub rev: u64,
    /// The machine that has the address its notifications go to.
    #[serde(default, skip_serializing_if = "none")]
    pub push: Option<MachineId>,
    /// The pairings of an older kind that became this one.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub legacy: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "is_not")]
    pub removed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Served {
    pub rev: u64,
    pub list: Items<Origin, SERVED>,
}

fn is_not(removed: &bool) -> bool {
    !removed
}

/// What a machine signs to let another in, for the `epoch`th time.
pub fn admits_machine(group: &str, id: &str, epoch: u64) -> String {
    format!("boite-group-admit\n{group}\n{id}\n{epoch}")
}

pub fn admits_device(group: &str, id: &str, role: Role) -> String {
    let role = if role == Role::Owner { "owner" } else { "device" };
    format!("boite-group-device\n{group}\n{id}\n{role}")
}

pub fn vouches_for_box(id: &str, sealed: &str) -> String {
    format!("boite-group-box\n{id}\n{sealed}")
}

/// What the entries of the lists have in common.
trait Entry: Clone + Serialize {
    fn id(&self) -> &str;
    fn rev(&self) -> u64;
    fn is_removed(&self) -> bool;
}

macro_rules! entries {
    ($($entry:ty: $($id:ident).+;)+) => {$(
        impl Entry for $entry {
            fn id(&self) -> &str {
                &self.$($id).+
            }

            fn rev(&self) -> u64 {
                self.rev
            }

            fn is_removed(&self) -> bool {
                self.removed
            }
        }
    )+};
}

entries! {
    Member: card.core_id;
    Paired: id;
    Device: id;
}

/// A list on the wire, and by id here.
mod listed {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};

    pub fn serialize<E: Entry, S: Serializer>(entries: &BTreeMap<String, E>, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(entries.values())
    }

    pub fn deserialize<'de, E: Entry + DeserializeOwned, D: Deserializer<'de>>(
        from: D,
    ) -> Result<BTreeMap<String, E>, D::Error> {
        let list = Vec::<E>::deserialize(from)?;
        let count = list.len();
        let entries: BTreeMap<_, _> = list.into_iter().map(|entry| (entry.id().to_string(), entry)).collect();
        if entries.len() == count { Ok(entries) } else { Err(D::Error::custom("something is listed twice")) }
    }
}

impl Card {
    /// Whether it is one: with a key that gives it its name, and its own word for the other key.
    pub fn check(&self) -> Result<()> {
        let id = &self.core_id;
        must(
            keys::name_of(&self.public_key).as_ref() == Some(id),
            "coreId: expected the fingerprint of its public key",
        )?;
        must(is_key(&self.sealed), "box: expected an X25519 public key in base64url")?;
        must(
            keys::vouched(&self.public_key, &vouches_for_box(id, &self.sealed), &self.box_sig),
            "boxSig: expected this machine's signature over its box key",
        )?;
        must(is_text(&self.name, 100), "name: expected 1 to 100 characters")
    }
}

impl Roster {
    /// Refuses what no machine would write, and whoever is listed without the signature of one that is too.
    pub fn check(&self) -> Result<()> {
        let is_name = is_text(&self.id, 64) && is_text(&self.name, 80);
        must(is_name, "roster: expected a group with an id and a name")?;
        let is_full = self.cores.len() > MACHINES_EVER * OVERSHOOT
            || self.devices.len().max(self.device_keys.len()) > DEVICES_EVER * OVERSHOOT
            || self.members().count() > MACHINES * OVERSHOOT;
        must(!is_full, "roster: it lists more machines or devices than a group has")?;
        let revisions = [self.name_rev, self.settings_home_rev, self.bots_home_rev];
        let revisions = revisions.into_iter().flatten().chain(self.revisions());
        must(revisions.into_iter().all(is_count), "roster: expected revisions that are positive integers")?;
        for (id, member) in &self.cores {
            member.card.check()?;
            must(is_count(member.epoch), "roster.cores: expected an epoch that is a positive integer")?;
            let by = &member.admit.by.0;
            let may = by != id || *id == self.founder.0 && member.epoch == 1;
            let is_in = may && self.signed(&member.admit, &admits_machine(&self.id, id, member.epoch));
            // One that is removed is let in nowhere: whoever let it in may be unknown here.
            must(
                member.removed || is_in,
                "roster.cores: a machine has no valid admission by a machine of this roster",
            )?;
        }
        for (id, device) in &self.device_keys {
            let is_named = keys::device_name(&device.public_key).as_ref() == Some(id);
            must(is_named, "roster.deviceKeys: expected ids that are the SHA-256 of their public key")?;
            must(is_text(&device.name, 100) && device.at.0 > 0, "roster.deviceKeys: expected a name and a date")?;
            let legacy = device.legacy.len() <= LEGACY && device.legacy.iter().all(|id| home(id).is_some());
            must(legacy, "roster.deviceKeys: expected older pairings as <core id>:<session id>")?;
            let is_in = self.signed(&device.admit, &admits_device(&self.id, id, device.role));
            must(
                device.removed || is_in,
                "roster.deviceKeys: a device has no valid admission by a machine of this roster",
            )?;
        }
        let devices = self.devices.values().all(|device| is_text(&device.name, 100) && home(&device.id).is_some());
        must(devices, "roster.devices: expected devices with a name and <core id>:<session id>")?;
        let origins = self.origins.keys().all(|id| is_id(id));
        must(origins, "roster.origins: expected machine ids")
    }

    fn signed(&self, admit: &Admission, said: &str) -> bool {
        self.cores.get(&admit.by.0).is_some_and(|by| keys::vouched(&by.card.public_key, said, &admit.sig))
    }

    fn revisions(&self) -> impl Iterator<Item = u64> {
        let cores = self.cores.values().map(Entry::rev);
        let devices = self.devices.values().map(Entry::rev).chain(self.device_keys.values().map(Entry::rev));
        cores.chain(devices).chain(self.origins.values().map(|served| served.rev))
    }

    /// The count of the next change.
    pub fn next(&self) -> u64 {
        self.revisions().max().unwrap_or_default() + 1
    }

    /// The machines that are in.
    pub fn members(&self) -> impl Iterator<Item = &Member> {
        self.cores.values().filter(|member| !member.removed)
    }

    pub fn member(&self, id: &str) -> Option<&Member> {
        self.cores.get(id).filter(|member| !member.removed)
    }

    /// A device with a key goes with nobody but whoever let it in.
    pub fn device(&self, id: &str) -> Option<&Device> {
        self.device_keys.get(id).filter(|device| !device.removed && self.member(&device.admit.by.0).is_some())
    }

    /// A device with a token of one machine goes with that machine.
    pub fn paired(&self, id: &str) -> Option<&Paired> {
        self.devices
            .get(id)
            .filter(|device| !device.removed && home(id).is_some_and(|home| self.member(home).is_some()))
    }

    /// Where a machine answers: its own addresses, then those that pages of it came from.
    pub fn addresses(&self, id: &str) -> Vec<String> {
        let own = self.cores.get(id).map_or(&[][..], |member| &member.card.addresses.0);
        let served = self.origins.get(id).map_or(&[][..], |served| &served.list.0);
        own.iter().chain(served.iter().filter(|origin| !own.contains(origin))).map(|origin| origin.0.clone()).collect()
    }

    /// Whether `origin` is the address of a machine that is in.
    pub fn serves(&self, origin: &str) -> bool {
        self.members().any(|member| self.addresses(&member.card.core_id).iter().any(|address| address == origin))
    }

    /// A role whose machine is not in any more is nobody's, and every machine says so with the same count.
    pub fn vacate(&mut self) {
        let is_gone = |home: &Option<MachineId>| home.as_ref().is_some_and(|home| self.member(&home.0).is_none());
        let (settings, bots) = (is_gone(&self.settings_home), is_gone(&self.bots_home));
        for (is_gone, home, rev) in [
            (settings, &mut self.settings_home, &mut self.settings_home_rev),
            (bots, &mut self.bots_home, &mut self.bots_home_rev),
        ] {
            if is_gone {
                *home = None;
                *rev = Some(rev.unwrap_or_default() + 1);
            }
        }
    }
}

/// What a machine that has `mine` keeps once it was told `theirs`.
pub fn merge(mine: &Roster, theirs: &Roster) -> Roster {
    let mut merged = Roster {
        cores: merge_machines(&mine.cores, &theirs.cores),
        devices: merge_entries(&mine.devices, &theirs.devices, |_, _| {}),
        device_keys: merge_entries(&mine.device_keys, &theirs.device_keys, |winner, other| {
            // The same key can have taken over a pairing on each of two machines: both go when it does.
            winner.legacy = winner.legacy.union(&other.legacy).take(LEGACY).cloned().collect();
        }),
        origins: mine.origins.clone(),
        ..mine.clone()
    };
    if is_later((theirs.name_rev, &theirs.name), (mine.name_rev, &mine.name)) {
        (merged.name, merged.name_rev) = (theirs.name.clone(), theirs.name_rev);
    }
    let of = |home: &Option<MachineId>| home.as_ref().map_or_else(String::new, |home| home.0.clone());
    let settings = |roster: &Roster| (roster.settings_home_rev, of(&roster.settings_home));
    if is_later(settings(theirs), settings(mine)) {
        (merged.settings_home, merged.settings_home_rev) = (theirs.settings_home.clone(), theirs.settings_home_rev);
    }
    let bots = |roster: &Roster| (roster.bots_home_rev, of(&roster.bots_home));
    if is_later(bots(theirs), bots(mine)) {
        (merged.bots_home, merged.bots_home_rev) = (theirs.bots_home.clone(), theirs.bots_home_rev);
    }
    for (id, served) in &theirs.origins {
        let said = |served: &Served| (served.rev, text(&served.list));
        if merged.origins.get(id).is_none_or(|known| said(served) > said(known)) {
            merged.origins.insert(id.clone(), served.clone());
        }
    }
    merged.vacate();
    merged
}

/// Between two choices with the same count, every machine takes the same one. One that has no count is no choice.
fn is_later<T: Ord>(theirs: (Option<u64>, T), mine: (Option<u64>, T)) -> bool {
    theirs.0.is_some() && theirs > mine
}

/// A machine that is let in anew has to be let in by one that is in here, or by one that this very list lets in.
fn merge_machines(mine: &BTreeMap<String, Member>, theirs: &BTreeMap<String, Member>) -> BTreeMap<String, Member> {
    let mut merged = mine.clone();
    // Who may let others in: a removal heard in the same breath does not undo what was signed before it.
    let mut members: BTreeSet<&str> = mine.iter().filter(|(_, it)| !it.removed).map(|(id, _)| &**id).collect();
    let mut waiting: Vec<_> = theirs.iter().collect();
    loop {
        let before = waiting.len();
        waiting.retain(|(id, member)| {
            let known = merged.get(*id);
            let is_new = known.is_none_or(|known| known.epoch < member.epoch);
            let is_later = known.is_some_and(|known| known.epoch == member.epoch && wins(*member, known));
            if is_new && !member.removed && !members.contains(&*member.admit.by.0) {
                return true;
            }
            if is_new && !member.removed {
                members.insert(id);
            }
            if is_new || is_later {
                merged.insert((*id).clone(), (*member).clone());
            }
            false
        });
        if waiting.is_empty() || waiting.len() == before {
            return merged;
        }
    }
}

fn merge_entries<E: Entry>(
    mine: &BTreeMap<String, E>,
    theirs: &BTreeMap<String, E>,
    both: impl Fn(&mut E, &E),
) -> BTreeMap<String, E> {
    let mut merged = mine.clone();
    for (id, entry) in theirs {
        let next = match merged.get(id) {
            None => entry.clone(),
            Some(known) => {
                let (winner, other) = if wins(entry, known) { (entry, known) } else { (known, entry) };
                let mut winner = winner.clone();
                both(&mut winner, other);
                winner
            }
        };
        merged.insert(id.clone(), next);
    }
    merged
}

/// Whether `a` is the last word on something that `b` tells of too. A removal always is.
fn wins<E: Entry>(a: &E, b: &E) -> bool {
    let said = |entry: &E| (entry.is_removed(), entry.rev(), text(entry));
    said(a) > said(b)
}

/// How two entries with the same count are told apart, as every version does it: by their JSON, in units of UTF-16.
fn text(entry: &impl Serialize) -> Vec<u16> {
    serde_json::to_string(entry).expect("an entry serialises").encode_utf16().collect()
}

fn must(is_so: bool, expected: &str) -> Result<()> {
    if is_so { Ok(()) } else { Err(Error::Invalid(expected.into())) }
}

fn is_count(rev: u64) -> bool {
    (1..=LARGEST).contains(&rev)
}

fn is_text(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.encode_utf16().count() <= most
}

pub fn is_id(id: &str) -> bool {
    serde_json::from_value::<MachineId>(id.into()).is_ok()
}

/// 32 bytes, written the one way there is.
fn is_key(key: &str) -> bool {
    BASE64.decode(key).is_ok_and(|key| key.len() == 32)
}

/// The machine that a device with a token has it from.
pub fn home(id: &str) -> Option<&str> {
    let (home, session) = id.split_once(':')?;
    let is_session = (1..=100).contains(&session.len())
        && session.bytes().all(|letter| letter.is_ascii_alphanumeric() || letter == b'_');
    (is_id(home) && is_session).then_some(home)
}

/// The first characters of a name that fit, or `other` when nothing is left of it.
pub fn named(name: &str, most: usize, other: &str) -> String {
    let mut units = 0;
    let fits = |letter: &char| {
        units += letter.len_utf16();
        units <= most
    };
    let name: String = name.trim().chars().take_while(fits).collect();
    if name.trim().is_empty() { other.into() } else { name }
}

/// A new name for a group.
pub fn new_id() -> String {
    format!("grp_{}", &token::new()[..20])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{group::seal, keys::Keys};
    use std::{env, fs, process};

    fn keys(name: &str) -> Keys {
        let folder = env::temp_dir().join(format!("boite-roster-{}-{name}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let keys = Keys::load(&folder, None, false).unwrap();
        fs::remove_dir_all(folder).unwrap();
        keys
    }

    fn member(own: &Keys, by: &Keys, epoch: u64) -> Member {
        let card = Card {
            core_id: own.id.clone(),
            name: "A machine".into(),
            public_key: own.public.clone(),
            sealed: own.sealed_public.clone(),
            box_sig: own.sign(&vouches_for_box(&own.id, &own.sealed_public)),
            addresses: Items(vec![Origin("http://127.0.0.1:1".into())]),
            os: None,
        };
        let admit = Admission { by: MachineId(by.id.clone()), sig: by.sign(&admits_machine("grp", &own.id, epoch)) };
        Member { card, epoch, admit, rev: 1, removed: false }
    }

    fn device(public: &str, by: &Keys) -> Device {
        let id = keys::device_name(public).unwrap();
        let admit = Admission { by: MachineId(by.id.clone()), sig: by.sign(&admits_device("grp", &id, Role::Device)) };
        let (public_key, name) = (public.into(), "Phone".into());
        let legacy = BTreeSet::new();
        Device {
            id,
            public_key,
            name,
            role: Role::Device,
            admit,
            at: Time(1),
            rev: 1,
            push: None,
            legacy,
            removed: false,
        }
    }

    /// The first is the founder, and let in the others.
    fn roster(machines: &[&Keys]) -> Roster {
        let cores = machines.iter().map(|own| (own.id.clone(), member(own, machines[0], 1))).collect();
        Roster {
            id: "grp".into(),
            name: "Home".into(),
            name_rev: None,
            settings_home: None,
            settings_home_rev: None,
            bots_home: None,
            bots_home_rev: None,
            founder: MachineId(machines[0].id.clone()),
            cores,
            devices: BTreeMap::new(),
            device_keys: BTreeMap::new(),
            origins: BTreeMap::new(),
        }
    }

    type Change<'a> = Box<dyn Fn(&mut Roster) + 'a>;
    type Case<'a> = (&'a str, Change<'a>, Change<'a>, Box<dyn Fn(&Roster) -> bool + 'a>);

    #[test]
    fn two_lists_make_the_same_one_in_any_order() {
        let (a, b, c) = (&keys("a"), &keys("b"), &keys("c"));
        let phone = &seal::public(&[7; 32]);
        let phone_id = &keys::device_name(phone).unwrap();
        let old = &format!("{}:ses_1", b.id);
        let named = |name: &'static str, rev| -> Change<'_> {
            Box::new(move |roster| (roster.name, roster.name_rev) = (name.into(), Some(rev)))
        };
        let machine = |rev, name: &'static str, removed| -> Change<'_> {
            Box::new(move |roster| {
                let member = roster.cores.get_mut(&b.id).unwrap();
                (member.rev, member.card.name, member.removed) = (rev, name.into(), removed);
            })
        };
        let phoned = |rev, legacy: &'static str, removed| -> Change<'_> {
            Box::new(move |roster| {
                let legacy = BTreeSet::from([format!("{}:{legacy}", b.id)]);
                let device = Device { rev, legacy, removed, ..device(phone, a) };
                roster.device_keys.insert(phone_id.clone(), device);
            })
        };
        let served = |rev, origin: &'static str| -> Change<'_> {
            let list = Items(vec![Origin(origin.into())]);
            Box::new(move |roster| drop(roster.origins.insert(a.id.clone(), Served { rev, list: list.clone() })))
        };
        let nothing = || -> Change<'_> { Box::new(|_| {}) };
        let is_named = |id: &'static str, roster: &Roster| roster.cores[&b.id].card.name == id;
        let cases: Vec<Case> = vec![
            ("the later name stays", named("First", 1), named("Aft", 2), Box::new(|it| it.name == "Aft")),
            ("one name of two given at once", named("One", 1), named("Two", 1), Box::new(|it| it.name == "Two")),
            ("a name that nobody chose gives way", nothing(), named("Den", 1), Box::new(|it| it.name == "Den")),
            (
                "the later word on a machine stays",
                machine(2, "Tower", false),
                machine(3, "Laptop", false),
                Box::new(|it| is_named("Laptop", it)),
            ),
            (
                "whoever was removed stays so",
                machine(2, "Tower", true),
                machine(9, "Laptop", false),
                Box::new(|it| it.member(&b.id).is_none()),
            ),
            (
                "unless it was let in anew",
                machine(9, "Tower", true),
                Box::new(|roster| drop(roster.cores.insert(b.id.clone(), member(b, a, 2)))),
                Box::new(|it| it.member(&b.id).is_some_and(|member| member.epoch == 2)),
            ),
            (
                "a machine comes in with the one that let it in",
                Box::new(|roster| drop(roster.cores.remove(&b.id))),
                Box::new(|roster| drop(roster.cores.insert(c.id.clone(), member(c, b, 1)))),
                Box::new(|it| it.members().count() == 3),
            ),
            ("a device is told of", nothing(), phoned(2, "ses_1", false), Box::new(|it| it.device(phone_id).is_some())),
            (
                "a device goes with all it was",
                phoned(5, "ses_1", false),
                phoned(2, "ses_2", true),
                Box::new(|it| it.device(phone_id).is_none() && it.device_keys[phone_id].legacy.len() == 2),
            ),
            (
                "the later list of origins stays",
                served(2, "https://b.example"),
                served(3, "https://a.example"),
                Box::new(|it| it.serves("https://a.example") && !it.serves("https://b.example")),
            ),
            (
                "the machine of the settings leaves its place",
                Box::new(|it| (it.settings_home, it.settings_home_rev) = (Some(MachineId(b.id.clone())), Some(1))),
                machine(2, "Tower", true),
                Box::new(|it| it.settings_home.is_none() && it.settings_home_rev == Some(2)),
            ),
            (
                "a pairing of a machine that left is nobody's",
                Box::new(|it| {
                    let (id, name) = (old.clone(), "Phone".into());
                    it.devices.insert(id.clone(), Paired { id, name, role: Role::Device, rev: 2, removed: false });
                }),
                machine(2, "Tower", true),
                Box::new(|it| it.devices.contains_key(old) && it.paired(old).is_none()),
            ),
        ];
        for (rule, mine, theirs, holds) in cases {
            let (mut one, mut other) = (roster(&[a, b]), roster(&[a, b]));
            mine(&mut one);
            theirs(&mut other);
            let merged = merge(&one, &other);
            merged.check().unwrap_or_else(|error| panic!("{rule}: {error:?}"));
            assert!(holds(&merged), "{rule}: {merged:?}");
            assert_eq!(merged, merge(&other, &one), "{rule}, whoever hears it first");
            assert_eq!(merged, merge(&merged, &other), "{rule}, and once is enough");
            let text = serde_json::to_string(&merged).unwrap();
            assert_eq!(merged, serde_json::from_str(&text).unwrap(), "{rule}, on the wire");
        }
    }

    #[test]
    fn nobody_lets_themselves_in() {
        let (a, b, c) = (&keys("d"), &keys("e"), &keys("f"));
        let mine = roster(&[a, b]);
        let with = |machines: &[Member]| {
            let mut roster = mine.clone();
            roster.cores.extend(machines.iter().map(|member| (member.card.core_id.clone(), member.clone())));
            roster
        };
        assert!(with(&[member(c, c, 1)]).check().is_err(), "a machine signs for itself");
        assert!(with(&[member(a, a, 2)]).check().is_err(), "even the founder, once it was removed");
        assert!(with(&[Member { epoch: 2, ..member(c, a, 1) }]).check().is_err(), "a signature is for one time");
        let mut other = with(&[]);
        other.device_keys.insert(c.id.clone(), Device { id: c.id.clone(), ..device(&seal::public(&[7; 32]), a) });
        assert!(other.check().is_err(), "a device has the name its key gives it");

        // Here the machine that lets it in was removed already: what it signs since then is worth nothing.
        let mut removed = mine.clone();
        removed.cores.get_mut(&b.id).unwrap().removed = true;
        let theirs = with(&[member(c, b, 1)]);
        assert!(theirs.check().is_ok() && merge(&removed, &theirs).member(&c.id).is_none());
        assert!(merge(&mine, &theirs).member(&c.id).is_some());
    }
}
