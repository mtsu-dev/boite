//! Two lists of a group become one, the same on every machine and in any order: what was changed last stays, whoever was
//! removed stays removed, and nobody comes in but by one that is in.

use super::roster::{Entry, LEGACY, Member, Roster, Served};
use api::rules::MachineId;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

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

#[cfg(test)]
mod tests {
    use super::{super::roster::*, *};
    use crate::{
        group::seal,
        keys::{self, Keys},
    };
    use api::{
        Time,
        devices::Role,
        rules::{Items, Origin},
    };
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
