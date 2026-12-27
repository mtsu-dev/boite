//! The switches of the settings, for every test that needs one turned.

use super::Window;
use app::App;
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

impl Window<'_> {
    /// Switches an experiment on, or off.
    #[track_caller]
    pub(super) fn switch(&mut self, name: &str) {
        self.click("Settings");
        self.reach("Experiments");
        self.flip(name);
        self.click("Back to conversations");
        self.gone("Back to conversations");
    }

    /// Presses the switch of a setting.
    #[track_caller]
    pub(super) fn flip(&mut self, name: &str) {
        // A person waits as well for one that cannot be turned yet.
        self.until(name, |window| {
            let switch = window.query_by_role_and_label(Role::Switch, name);
            switch.is_some_and(|switch| !switch.accesskit_node().is_disabled())
        });
        let on = |window: &Harness<App>| {
            window.query_by_role_and_label(Role::Switch, name).map(|switch| switch.accesskit_node().toggled())
        };
        let was = on(&self.harness);
        // A page is longer than the window.
        self.harness.get_by_role_and_label(Role::Switch, name).scroll_to_me();
        self.harness.run_steps(4);
        self.take(Role::Switch, name);
        self.until("the switch turns", |window| on(window).is_some_and(|now| Some(now) != was));
    }
}
