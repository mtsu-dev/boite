//! The machines that the app before this window reached by a link of their own, and that the group does not have: from
//! here they are reached once they are in it.

use super::table::value;
use crate::{
    app::Order,
    form::{Form, sure_sign, sure_sign_wide},
    kept::Past,
    texts::Text,
    theme::icon,
};
use api::group::Group;
use serde::Deserialize;

const TITLE: Text = Text("Not in the group", "Hors du groupe");
const TO_JOIN: Text = Text(
    "To bring one back, open Machines and updates there, add a device, and paste its link below.",
    "Pour en retrouver une, ouvrez-y Machines et mises à jour, ajoutez un appareil et collez son lien plus bas.",
);
const TO_ADD: Text = Text(
    "To bring one back, add a device below and paste its link on that machine, under Join.",
    "Pour en retrouver une, ajoutez un appareil plus bas et collez son lien sur cette machine, sous Rejoindre.",
);
const REMOVE: Text = Text("Remove machine", "Retirer la machine");
const KEY: &str = "window.unlisted";

/// Nothing once each one is back, or was removed.
pub fn show(form: &mut Form, group: Option<&Group>) {
    let set = form.view.set;
    let mut all = Vec::<Past>::deserialize(value(&form.view, KEY)).unwrap_or_default();
    let before = all.len();
    let cores = group.map_or(&[][..], |group| &group.cores);
    let bare = |address: &str| address.trim_end_matches('/').to_lowercase();
    all.retain(|one| {
        let is_it = |address: &String| bare(address) == bare(&one.address);
        cores.iter().all(|core| core.core_id != one.core && !core.addresses.iter().any(is_it))
    });
    let mut gone = None;
    if !all.is_empty() {
        form.card(set.words.say(TITLE), |form| {
            form.note(set.words.say(if cores.len() < 2 { TO_JOIN } else { TO_ADD }), set.theme.muted);
            for (nth, one) in all.iter().enumerate() {
                form.part(("unlisted", nth), true, |form| {
                    form.sign(icon::MONITOR);
                    let remove = (one.called(), set.words.say(REMOVE));
                    let place = form.told(one.called(), "", one.under(), sure_sign_wide(form.ui, set, remove));
                    if sure_sign(form.ui, set, place, remove, icon::TRASH) {
                        gone = Some(nth);
                    }
                });
            }
        });
    }
    gone.into_iter().for_each(|nth| drop(all.remove(nth)));
    if all.len() != before {
        form.orders.push(Order::Set(KEY, serde_json::to_value(all).unwrap_or_default()));
    }
}
