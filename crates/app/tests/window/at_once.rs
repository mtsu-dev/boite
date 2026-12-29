//! What a person sends shows at once, and what it needs was made ready while they wrote it.

use super::{Core, Window, commands::repository};
use api::projects::{Add, Drafts};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;
use std::{path::Path, process::Command, sync::atomic::Ordering::Relaxed};

impl Window<'_> {
    /// How many times it is said: the rail of the prompts has it too, on a button.
    fn times(&self, text: &str) -> usize {
        self.harness.query_all(By::new().role(Role::Label).label_contains(text)).count()
    }
}

/// The worktrees of the project.
fn worktrees(core: &Core) -> Vec<String> {
    let site = core.folder.join("site");
    let told = Command::new("git").arg("-C").arg(site).args(["worktree", "list", "--porcelain"]).output().unwrap();
    let told = String::from_utf8(told.stdout).unwrap();
    // The first one is the folder itself.
    told.lines().filter_map(|line| line.strip_prefix("worktree ")).skip(1).map(Into::into).collect()
}

#[test]
fn a_worktree_is_there_before_the_first_prompt_is_sent() {
    let Some(core) = Core::among("prepared", 0, repository) else { return };
    core.does::<Add>(json!({ "path": core.folder.join("site").display().to_string() }));
    let mut window = core.window();
    window.see("Project: site");
    window.click("Add to the message");
    window.take(Role::CheckBox, "Worktree");
    window.key(Modifiers::NONE, Key::Escape);
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Work apart");
    window.until("its worktree", |_| worktrees(&core).len() == 1);
    let ready = worktrees(&core);
    assert!(core.threads().is_empty(), "nothing was sent");

    window.key(Modifiers::NONE, Key::Enter);
    // Git follows the links on the way to a folder, and a Mac has its temporary ones behind one.
    let name = Path::new(&ready[0]).file_name();
    window.until("the answer", |_| core.threads().iter().any(|thread| Path::new(&thread.cwd).file_name() == name));
    core.rests(core.threads()[0].id);
    window.gone("Stop");
    window.wait();
    assert_eq!((core.threads().len(), window.times("Work apart")), (1, 2), "said once, and answered once");

    // One that is erased leaves nothing behind.
    window.key(Modifiers::COMMAND, Key::N);
    window.see("Start a conversation in");
    window.click("Add to the message");
    window.take(Role::CheckBox, "Worktree");
    window.key(Modifiers::NONE, Key::Escape);
    window.harness.get_by_role(Role::MultilineTextInput).type_text("No");
    window.until("another worktree", |_| worktrees(&core).len() == 2);
    window.key(Modifiers::NONE, Key::Backspace);
    window.key(Modifiers::NONE, Key::Backspace);
    window.until("its end", |_| worktrees(&core) == ready);
}

#[test]
fn what_is_sent_shows_before_the_core_hears_of_it() {
    let Some(core) = Core::paced("at-once", 0) else { return };
    let thread = core.conversation("One", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.click("One");
    window.see("Hello");
    window.gone("Stop");
    core.stalled(|| {
        window.write("Are you there?");
        window.harness.run_steps(3);
        assert_eq!((window.times("Are you there?"), window.text()), (1, String::new()));
    });
    let answered = |window: &mut Window, text: &str| {
        window.until("the answer", |window| {
            window.query_all(By::new().role(Role::Label).label_contains(text)).count() == 2
        });
        window.gone("Stop");
        window.wait();
        assert_eq!(window.times(text), 2, "said once, and answered once");
    };
    answered(&mut window, "Are you there?");

    // The same of the one that begins a conversation, which is not there yet.
    window.key(Modifiers::COMMAND, Key::N);
    window.see("Start a conversation in");
    core.stalled(|| {
        window.write("A new one");
        window.harness.run_steps(3);
        assert_eq!((window.times("A new one"), window.times("Starting agent")), (1, 1));
        assert!(window.harness.query_by_label("Start a conversation in").is_none());
    });
    answered(&mut window, "A new one");
    assert_eq!(core.threads().len(), 2);
}

/// Who begins another one meanwhile is not taken back to the first, nor shown its prompt.
#[test]
fn another_conversation_begins_while_the_first_is_made() {
    let Some(core) = Core::paced("two-at-once", 0) else { return };
    let mut window = core.window();
    window.see("Permission: Ask first");
    core.stalled(|| {
        window.write("The first one");
        window.harness.run_steps(3);
        assert_eq!(window.times("Starting agent"), 1);
        window.key(Modifiers::COMMAND, Key::N);
        window.harness.run_steps(3);
        assert_eq!(window.times("Starting agent"), 0);
    });
    window.until("the first one", |_| !core.threads().is_empty());
    core.rests(core.threads()[0].id);
    window.wait();
    window.see("Start a conversation in");
    assert_eq!(core.threads().len(), 1);
}

/// The core made it, and nobody heard. Asked again, it is the same one, whatever else was refused at that moment.
#[test]
fn a_conversation_whose_answer_was_lost_is_not_made_twice() {
    let english = ("en", "Permission: Ask first", "Model: Echo", ["Add to favorites", "Remove from favorites"]);
    let french = ("fr", "Permission: Demander", "Modèle: Echo", ["Ajouter aux favoris", "Retirer des favoris"]);
    for (language, ready, model, stars) in [english, french] {
        let Some(core) = Core::paced("lost-answer", 0) else { return };
        core.does::<Drafts>(json!({}));
        let door = core.guarded();
        let mut window = core.window_in(language, |app| app);
        window.see(ready);
        window.click(model);
        window.see(stars[0]);
        door.is_deaf.store(true, Relaxed);
        for star in [stars[0], stars[1], stars[0]] {
            window.click(star);
        }
        window.key(Modifiers::NONE, Key::Escape);
        window.gone(stars[1]);
        window.write("Only once");
        window.until("its conversation", |_| !core.threads().is_empty());
        door.is_deaf.store(false, Relaxed);
        door.cuts();
        window.until("the answer", |window| {
            window.query_all(By::new().role(Role::Label).label_contains("Only once")).count() == 2
        });
        core.rests(core.threads()[0].id);
        window.wait();
        assert_eq!((core.threads().len(), window.times("Only once")), (1, 2), "said once, and answered once");
        assert_eq!(window.text(), "", "nothing came back in the box");
    }
}

/// Nobody could find it any more, nor erase it.
#[test]
fn an_incognito_conversation_that_is_left_while_it_is_made_goes_too() {
    let Some(core) = Core::paced("lost-incognito", 0) else { return };
    core.does::<Drafts>(json!({}));
    let door = core.guarded();
    let mut window = core.window();
    window.see("Permission: Ask first");
    window.click("Incognito");
    window.see("are erased when you leave it");
    door.is_deaf.store(true, Relaxed);
    window.write("A secret of mine");
    window.until("its conversation", |_| core.threads().iter().any(|thread| thread.incognito));
    window.key(Modifiers::COMMAND, Key::N);
    window.harness.run_steps(3);
    door.is_deaf.store(false, Relaxed);
    door.cuts();
    window.until("its end", |_| core.threads().is_empty());
    window.wait();
    assert_eq!(window.times("A secret of mine"), 0);
}
