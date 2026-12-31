//! The releases that can be had now: the card opens by itself once for each, until the person puts it off.

use super::{At, Part};
use crate::{app::Order, store::Store};
use egui::{Id, Popup, Response, Ui};
use serde_json::Value;
use std::collections::HashSet;

/// How many are kept of those put off.
const MOST: usize = 200;

/// The name of a release that a button of the card can bring to this machine, or finish.
pub fn of(store: &Store, part: &Part) -> Option<String> {
    let is_offered = part.at.begins() || matches!(part.at, At::Ready(_));
    is_offered.then(|| format!("{}/{}@{}", store.core, part.id, part.to))
}

fn kept<'a>(store: &'a Store, name: &str) -> Option<&'a Value> {
    store.settings.get("window")?.get(name)
}

fn put_off(store: &Store) -> impl Iterator<Item = &str> {
    kept(store, "put_off").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

/// Those the person did not put off. None before the core says which machine this is: their names have it.
pub fn fresh(store: &Store, offers: &[String]) -> Vec<String> {
    if store.core.is_empty() {
        return Vec::new();
    }
    offers.iter().filter(|offer| !put_off(store).any(|one| one == *offer)).cloned().collect()
}

/// Puts these off, until there is a newer one.
pub fn later(store: &Store, offers: Vec<String>) -> Order {
    let mut all: Vec<_> =
        put_off(store).filter(|one| !offers.iter().any(|offer| offer == one)).map(Into::into).collect();
    all.extend(offers);
    all.drain(..all.len().saturating_sub(MOST));
    Order::Set("window.put_off", all.into())
}

/// Opens the card for a release it did not open for yet, unless the person is at something that this would close, or was
/// not shown around yet. What comes while it is open was seen there.
pub fn comes(ui: &Ui, store: &Store, button: &Response, mut fresh: Vec<String>, moved: bool) {
    let toured = kept(store, "toured").and_then(Value::as_u64).is_some_and(|toured| toured > 0);
    let popup = Popup::default_response_id(button);
    let is_open = Popup::is_id_open(ui.ctx(), popup);
    let is_covered = !is_open && Popup::is_any_open(ui.ctx());
    let is_taken = is_covered || ui.memory(|memory| memory.top_modal_layer().is_some());
    fresh.extend(moved.then(|| "moved".into()));
    if !toured || is_taken || fresh.is_empty() {
        return;
    }
    let is_new = ui.data_mut(|data| {
        let known = data.get_temp_mut_or_default::<HashSet<String>>(Id::unique("updates offered"));
        let before = known.len();
        known.extend(fresh);
        known.len() > before
    });
    if is_new && !is_open {
        Popup::open_id(ui.ctx(), popup);
    }
}

#[cfg(test)]
mod tests {
    use super::{super::parts, *};
    use crate::{
        desk::update::{Phase, State},
        words::Words,
    };
    use api::update::Channel;

    #[test]
    fn a_release_that_was_put_off_stays_so_before_the_machine_answers() {
        let update = State {
            phase: Phase::Available,
            current: "2.0.0".into(),
            version: Some("2.1.0".into()),
            channel: Channel::Stable,
            received: 0,
            total: None,
            why: None,
            checked: None,
            moved: None,
        };
        let all = |store: &Store| -> Vec<_> {
            parts(store, Words::of("en")).iter().filter_map(|part| of(store, part)).collect()
        };
        let mut store = Store { update: Some(update), ..Store::default() };
        store.settings.insert("window".into(), serde_json::json!({ "put_off": ["shed/app@2.1.0"] }));
        assert!(fresh(&store, &all(&store)).is_empty(), "the card would come back at each start");
        store.core = "shed".into();
        assert_eq!(all(&store), ["shed/app@2.1.0"]);
        assert!(fresh(&store, &all(&store)).is_empty());
    }
}
