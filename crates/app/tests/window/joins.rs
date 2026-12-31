//! Several mochis made into one, and brought back.

use super::{Core, Window};
use api::{
    MochiId,
    mochis::{Get, Standing},
};
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

impl Core {
    /// The mochis that are not put away, by their names.
    fn names(&self) -> Vec<String> {
        let all = self.call::<Get>(json!({})).profiles.into_iter();
        let mut names: Vec<_> =
            all.filter(|one| one.own.status != Standing::Archived).map(|one| one.own.name).collect();
        names.sort();
        names
    }
}

impl Window<'_> {
    fn is_checked(&self, name: &str) -> bool {
        let found = self.harness.query_by_role_and_label(Role::CheckBox, name);
        found.is_some_and(|found| found.accesskit_node().toggled() == Some(Toggled::True))
    }

    /// Checks it, once the core says that it can go with the others.
    fn checks(&mut self, name: &str) {
        self.until("one that can be checked", |window| {
            let found = window.query_by_role_and_label(Role::CheckBox, name);
            found.is_some_and(|found| !found.accesskit_node().is_disabled())
        });
        while !self.is_checked(name) {
            self.picks(Role::CheckBox, name);
            // What is read is of the frame before.
            self.harness.run_steps(3);
        }
    }

    /// Waits until a button can be pressed, and does.
    fn does(&mut self, name: &str) {
        self.until(name, |window| {
            let found = window.query_by_role_and_label(Role::Button, name);
            found.is_some_and(|found| !found.accesskit_node().is_disabled())
        });
        self.click(name);
    }

    fn merges(&mut self, name: &str) {
        self.press(name);
        self.click(&format!("Actions of {name}"));
        self.click("Merge into one");
    }
}

fn two(core: &Core) -> [MochiId; 2] {
    ["Ada", "Bea"].map(|name| core.mochi(name, None))
}

#[test]
fn two_mochis_become_one_and_come_back() {
    let Some(core) = Core::paced("joins", 0) else { return };
    two(&core);
    let mut window = core.window();
    window.merges("Ada");
    window.see("Check at least two mochis.");
    window.checks("Bea");
    // What goes where is said before anything is done.
    window.see("a short map, always loaded");
    window.see("archived, not deleted: you can undo");
    window.see("2 mochis → 1");
    window.fits(&["Merge", "Close"]);
    assert_eq!(core.names(), ["Ada", "Bea"]);
    window.fill("Name of the merged mochi", "Ops");
    window.does("Merge");
    window.see("follows 2 domains: Ada, Bea");
    assert_eq!(core.names(), ["Ops"]);
    // Its first turn runs at once, and nothing can be undone meanwhile.
    window.see("Ops, Done");
    window.does("Undo");
    // As it was before, with the name that was given and the same ones checked.
    window.until("both of them", |_| core.names() == ["Ada", "Bea"]);
    window.see("Your mochis");
    window.until("Bea", |window| window.query_by_role_and_label(Role::CheckBox, "Bea").is_some());
    assert!(window.is_checked("Ada") && window.is_checked("Bea"));
    window.click("Close");
    window.gone("Merge mochis");
}

#[test]
fn one_that_waits_for_an_answer_says_so_and_is_answered_from_there() {
    let Some(core) = Core::paced("joins-waits", 0) else { return };
    two(&core);
    let mut window = core.window();
    window.press("Bea, Done");
    window.see("Actions of Bea");
    window.write("/ask Thursday or Friday?");
    window.see("Bea, Needs you, Answer: Thursday or Friday?");
    window.merges("Ada");
    window.see("Waits for your answer");
    window.does("Answer");
    // The dialog steps aside, and is where it was once the person comes back.
    window.see("Actions of Bea");
    window.gone("Merge mochis");
    window.click("Back to the merge");
    window.see("Merge mochis");
    window.see("Waits for your answer");
}
