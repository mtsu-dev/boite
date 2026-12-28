//! A person puts a mochi away, and has it back.

use super::Core;
use api::mochis::{Get, Standing};
use app::App;
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;

#[test]
fn a_mochi_is_archived_once_its_name_was_written() {
    let Some(core) = Core::paced("mochi-puts", 0) else { return };
    core.mochi("Olive", None);
    let status = || core.call::<Get>(json!({})).profiles[0].own.status;
    let mut window = core.window();
    window.press("Olive, Done");
    window.click("Actions of Olive");
    window.press("Archive");
    window.see("Archive \"Olive\"?");
    window.see("Mochi name");
    // What does it waits for the name, whole.
    let can_now = |window: &Harness<App>| {
        let mut all = window.query_all_by_role_and_label(Role::Button, "Archive");
        all.any(|button| !button.accesskit_node().is_disabled())
    };
    assert!(!can_now(&window.harness));
    window.fill("Mochi name", "Oliv");
    window.harness.run_steps(3);
    assert!(!can_now(&window.harness) && status() == Standing::Active);
    window.fill("Mochi name", "Olive");
    window.until("the button", can_now);
    window.click("Archive");
    window.until("it archived", |_| status() == Standing::Archived);
    window.see("This mochi is archived. Its conversation stays here to read.");
    window.click("Restore");
    window.until("it back", |_| status() == Standing::Active);
}

#[test]
fn a_long_list_of_rules_stays_in_its_field() {
    let Some(core) = Core::paced("mochi-rules", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    let rules: Vec<_> = (1..=12).map(|nth| format!("rule {nth}")).collect();
    window.fill("Alone", &rules.join("\n"));
    window.see("12 rules here: keep 8 at most, one per line.");
    let place = |name| window.harness.query_by_role_and_label(Role::MultilineTextInput, name).map(|field| field.rect());
    let own = place("Alone").unwrap();
    assert!(own.height() > 12.0 * 14.0, "{own:?}");
    let others: Vec<_> = ["Shows you and waits", "Never, even with your go"].into_iter().filter_map(place).collect();
    assert!(!others.is_empty());
    assert!(others.iter().all(|other| !other.shrink(1.0).intersects(own)), "{own:?} {others:?}");
}
