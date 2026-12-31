//! What a phone keeps of the machine that it is of, by name: where that is, and what lets the phone in there and to the
//! others of its group. That of the machine before stays aside until the one of a new link let the phone in.

use std::collections::BTreeMap;

type Kept = BTreeMap<String, String>;

pub const TOKEN: &str = "token";
/// The core that this phone is of.
pub const ORIGIN: &str = "origin";
/// What the notifications of that core are sealed for.
pub const PUSH: &str = "push";
/// Before the names of what is aside.
const WAS: &str = "was.";

fn is_way(name: &str) -> bool {
    name == ORIGIN || name == PUSH || name.starts_with(TOKEN)
}

pub fn is_push(name: &str) -> bool {
    name.strip_prefix(WAS).unwrap_or(name) == PUSH
}

fn renames(all: &mut Kept, to: impl Fn(&str) -> Option<String>) {
    let new: Vec<_> = all.keys().filter_map(|name| Some((name.clone(), to(name)?))).collect();
    for (from, to) in new {
        if let Some(value) = all.remove(&from) {
            all.insert(to, value);
        }
    }
}

/// Goes to the machine at this address.
pub fn goes_to(all: &mut Kept, origin: &str) {
    if before(all).is_some_and(|was| was == origin) {
        goes_back(all);
    } else if all.get(ORIGIN).is_none_or(|now| now != origin) {
        // One that never let the phone in is not worth going back to.
        if all.contains_key(TOKEN) {
            stays(all, false);
            renames(all, |name| is_way(name).then(|| format!("{WAS}{name}")));
        } else {
            // It may be the same one at another address, which let go of the phone.
            renames(all, |name| (name == PUSH).then(|| format!("{WAS}{name}")));
        }
        all.retain(|name, _| !is_way(name));
        all.insert(ORIGIN.into(), origin.into());
    }
}

/// Goes back to the machine before, with all that let the phone in there.
pub fn goes_back(all: &mut Kept) {
    if has_before(all) {
        all.retain(|name, _| !is_way(name));
        renames(all, |name| name.strip_prefix(WAS).map(Into::into));
    }
}

/// Forgets the machine before: this one let the phone in. One that is the same goes on with its notifications.
pub fn stays(all: &mut Kept, is_same: bool) {
    if is_same {
        renames(all, |name| (name == format!("{WAS}{PUSH}")).then(|| PUSH.into()));
    }
    all.retain(|name, _| !name.starts_with(WAS));
}

fn before(all: &Kept) -> Option<&String> {
    all.get(&format!("{WAS}{ORIGIN}"))
}

pub fn has_before(all: &Kept) -> bool {
    before(all).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(all: &[(&str, &str)]) -> Kept {
        all.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect()
    }

    #[test]
    fn a_link_that_leads_nowhere_takes_nothing_from_the_machine_before() {
        let way = [("core", "one"), ("origin", "http://one"), ("push", "p"), ("token", "a"), ("token.two", "b")];
        let first = kept(&way);
        let mut all = first.clone();
        goes_to(&mut all, "http://none");
        assert_eq!((all.get(ORIGIN).unwrap().as_str(), all.get(TOKEN)), ("http://none", None));
        // Another one that is no better leaves the same machine to go back to, and so does its own link.
        goes_to(&mut all, "http://neither");
        assert!(has_before(&all));
        let mut own = all.clone();
        goes_to(&mut own, "http://one");
        goes_back(&mut all);
        assert_eq!((&all, &own), (&first, &first));
        // There is nothing to go back to any more.
        goes_back(&mut all);
        assert_eq!(all, first);
    }

    #[test]
    fn the_machine_before_is_forgotten_once_the_next_one_lets_the_phone_in() {
        let mut all = kept(&[("origin", "http://one"), ("push", "p"), ("token", "a"), ("token.two", "b")]);
        goes_to(&mut all, "http://two");
        assert_eq!(all.keys().filter(|name| is_push(name)).collect::<Vec<_>>(), ["was.push"]);
        stays(&mut all, false);
        all.insert(TOKEN.into(), "c".into());
        assert_eq!(all, kept(&[("origin", "http://two"), ("token", "c")]));
        // A new link of the same machine takes nothing away.
        goes_to(&mut all, "http://two");
        assert_eq!(all, kept(&[("origin", "http://two"), ("token", "c")]));
    }

    #[test]
    fn a_machine_that_changed_its_address_goes_on_with_its_notifications() {
        for token in [Some("a"), None] {
            for push in ["p", "off"] {
                let mut all = kept(&[("origin", "http://one"), ("push", push)]);
                all.extend(token.map(|token| (TOKEN.into(), token.into())));
                goes_to(&mut all, "http://none");
                goes_to(&mut all, "http://two");
                assert_eq!(all.get(PUSH), None);
                stays(&mut all, true);
                assert_eq!(all, kept(&[("origin", "http://two"), ("push", push)]));
            }
        }
    }
}
