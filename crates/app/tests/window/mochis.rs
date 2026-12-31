//! What a person does with a mochi.

mod busy;
mod info;
mod joins;
#[cfg(unix)]
mod leaves;
mod puts;
mod uses;
mod wakes;
mod whole;

use super::{Core, STUCK, Window};
use api::{
    Method, MochiId, ThreadId, accounts,
    merges::Preview,
    mochis::{Create, Get, GetBrain, GetConfig, PutOnDesk, PutPicture, PutPictureParams, Save, SaveBrain},
    notebooks::ListItems,
    questions,
};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, from_value, json};
use std::{
    thread,
    time::{Duration, Instant},
};
#[cfg(unix)]
use {super::reach, super::voice::holds, api::devices, client::Client, serde_json::from_slice, std::fs};

const EDGE: &str = "Resize the panel. Double-click for the default width";
/// Three pixels by three, all of a red.
const RED: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAMAAAADCAIAAADZSiLoAAAAEElEQVR4nGM4YaMBQQxYWACj8gqNnuHqhwAAAABJRU5ErkJggg==";

impl Core {
    pub(super) fn call<M: Method>(&self, params: Value) -> M::Answer {
        self.runtime.block_on(self.client.call::<M>(&from_value(params).unwrap())).unwrap()
    }

    /// A mochi of this name, that wears a picture or a robot of its own.
    pub fn mochi(&self, name: &str, picture: Option<&str>) -> MochiId {
        let accounts = self.call::<accounts::List>(json!({}));
        let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
        let avatar = picture.map(|picture| {
            let picture = PutPictureParams { data_url: picture.into(), thread_id: None };
            self.call::<PutPicture>(json!(picture)).avatar
        });
        let runs = json!({
            "providerId": "echo", "accountId": account, "model": null, "effort": null, "permissionMode": "default",
        });
        let value =
            json!({ "name": name, "selection": runs, "status": "active", "avatar": avatar.unwrap_or_default() });
        self.call::<Save>(json!({ "value": value })).id
    }

    /// Waits until every mochi has answered and has kept what it takes from its answer. Until then the core refuses to
    /// merge them, to write in their notebooks and to move their folders.
    pub fn mochis_rest(&self) {
        let works =
            || self.call::<Preview>(json!({ "agentIds": [] })).candidates.iter().any(|one| one.blocked.is_some());
        let start = Instant::now();
        while works() {
            assert!(start.elapsed() < STUCK, "a mochi never rests");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Window<'_> {
    /// Presses a button of a page, which may be below what is in view. It can go and come back meanwhile: the window looks
    /// for newer versions by itself as it opens, and the button that asks for them says so until it did.
    #[track_caller]
    pub fn reach(&mut self, name: &str) {
        let place =
            |window: &Harness<App>| window.query_by_role_and_label(Role::Button, name).map(|button| button.rect());
        let start = Instant::now();
        loop {
            self.until(name, |window| place(window).is_some());
            self.harness.get_by_role_and_label(Role::Button, name).scroll_to_me();
            let was = place(&self.harness);
            // The page glides there, and ends beside it when something above it comes or goes meanwhile.
            self.harness.run_steps(30);
            let screen = self.harness.ctx.content_rect();
            if place(&self.harness) == was && was.is_some_and(|was| screen.contains_rect(was)) {
                break;
            }
            assert!(start.elapsed() < STUCK, "{name} never stays at its place");
        }
        self.click(name);
    }

    /// Opens a page of the settings.
    #[track_caller]
    pub fn page(&mut self, name: &str) {
        self.page_by(["Back to conversations", "Settings"], name);
    }

    /// The same by the names that the way back and the way in have in another language.
    #[track_caller]
    pub fn page_by(&mut self, [back, settings]: [&str; 2], name: &str) {
        // The window may have opened there.
        let is_there = |window: &Harness<App>| window.query_by_label(back).is_some();
        self.until("the way in", |window| is_there(window) || window.query_by_label(settings).is_some());
        if !is_there(&self.harness) {
            self.click(settings);
        }
        // Its tile, where the settings open, may have the same name: the list of the pages comes first.
        self.reach_first(name);
    }

    /// Presses the first button of this name, which may be out of view.
    #[track_caller]
    pub fn reach_first(&mut self, name: &str) {
        let first =
            |window: &Harness<App>| window.query_all_by_role_and_label(Role::Button, name).next().map(|one| one.rect());
        self.until(name, |window| first(window).is_some());
        self.harness.get_all_by_role_and_label(Role::Button, name).next().unwrap().scroll_to_me();
        self.harness.run_steps(30);
        self.hit(name, first);
    }

    /// Shows one of the parts of a page.
    #[track_caller]
    pub fn part(&mut self, name: &str) {
        self.take(Role::Tab, name);
    }

    /// Writes in a field of a form, the last of this name, and leaves it.
    #[track_caller]
    pub fn fill(&mut self, name: &str, text: &str) {
        self.fill_at(name, text, usize::MAX);
    }

    /// The same for the one at this place among those of this name, or the last.
    pub fn fill_at(&mut self, name: &str, text: &str, nth: usize) {
        let role = [Role::TextInput, Role::MultilineTextInput, Role::PasswordInput];
        let found = |window: &Harness<App>| {
            role.into_iter().find(|role| window.query_all_by_role_and_label(*role, name).next().is_some())
        };
        self.until(name, |window| found(window).is_some());
        let role = found(&self.harness).unwrap();
        let nth = nth.min(self.harness.get_all_by_role_and_label(role, name).count() - 1);
        let field = self.harness.get_all_by_role_and_label(role, name).nth(nth).unwrap();
        field.scroll_to_me();
        field.focus();
        self.harness.step();
        self.harness.step();
        self.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        self.harness.get_all_by_role_and_label(role, name).nth(nth).unwrap().type_text(text);
        self.harness.step();
        self.harness.step();
        self.key(Modifiers::NONE, Key::Tab);
    }
}

#[test]
fn a_person_talks_to_a_mochi() {
    let Some(core) = Core::paced("mochi", 0) else { return };
    core.conversation("A garden", "Hello");
    let mut window = core.window();
    // The window hears of the one that comes while it is open.
    core.mochi("Olive", Some(RED));
    window.until("its picture, in greys and in colours", |window| {
        let textures = window.ctx.tex_manager();
        textures.read().allocated().filter(|(_, texture)| texture.resolution == [3, 3]).count() == 2
    });
    // It said who it is.
    window.press("Olive, Done");
    window.see("Copy");
    window.write("/ask Thursday or Friday?");
    window.see("Olive, Needs you, Answer: Thursday or Friday?");
    // What a mochi may do is no choice for the next conversation.
    window.click("New conversation");
    window.see("Permission: Ask first");
    // It is listed with all that waits, and answered there.
    window.click("Activity, 1 needs you");
    window.click("Skip question");
    window.gone("Olive, Needs you, Answer: Thursday or Friday?");
}

#[test]
fn a_person_finds_a_mochi_by_its_name() {
    let Some(core) = Core::paced("mochi-search", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.see("Olive, Done");
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.step();
    window.harness.get_by_role(Role::TextInput).type_text("oliv");
    // The line has only its name; the list says how it stands too.
    window.until("its line", |window| window.query_by_role_and_label(Role::Button, "Olive").is_some());
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Actions of Olive");
}

#[cfg(unix)]
#[test]
fn what_is_said_before_the_conversation_came_is_in_view() {
    let Some(core) = Core::paced("mochi-early", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.see("Olive, Done");
    // It answers nothing while the person opens the conversation and writes there.
    holds(&core, "-STOP");
    window.press("Olive, Done");
    window.write("/say Painted.");
    holds(&core, "-CONT");
    // Nobody read what Olive said of itself before, which is longer than the window.
    window.see("Painted.");
}

#[test]
fn a_mochi_has_its_head_its_menu_and_its_side() {
    // It says all that it is told first, and then reads it again to remember: that is over soon.
    let Some(core) = Core::paced("mochi-side", 0) else { return };
    let id = core.mochi("Olive", None);
    let followed = core.conversation("The kitchen", "/say Painted.");
    core.call::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": followed, "watched": true }));
    let mut window = core.window();
    window.press("Olive, Done");
    // Its desk opens the first time: what it follows, and what it has not finished, which its brain keeps.
    window.see("Actions of Olive");
    window.see("Take The kitchen off its desk");
    // Alone there, it leaves more to the conversation than another panel does.
    let edge = |window: &Harness<App>| window.get_by_label(EDGE).rect().center().x;
    window.until("the desk at its place", |window| (885.0..900.0).contains(&edge(window)));
    window.click("Open The kitchen");
    window.see("Painted.");
    window.press("Olive, ");
    window.click("Actions of Olive");
    window.click("Brain");
    window.fill("Add something to follow", "Buy the paint");
    window.until("the new item", |_| {
        core.call::<ListItems>(json!({ "agentId": id })).items.iter().any(|item| item.text == "Buy the paint")
    });
    window.fill("Memory", "- He likes green");
    window.until("the memory", |_| core.call::<GetBrain>(json!({ "agentId": id })).memory.contains("likes green"));
    window.click("Back to the conversation");
    window.press("Buy the paint");
    window.click("Back to the conversation");
    window.click("Info");
    window.see("He likes green");
    // Its menu.
    window.click("Actions of Olive");
    window.click("Rename");
    window.until("the field of its name", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.get_by_role(Role::TextInput).type_text("Basil");
    window.key(Modifiers::NONE, Key::Enter);
    window.press("Basil's settings");
    window.click("Back to the conversation");
    // Its routine has a button of that name too, in the panel.
    window.click("Hide the panel");
    window.gone("Pause");
    window.click("Actions of Basil");
    window.click("Pause");
    window.see("Paused");
    // Its desk was put away, and does not come back with it.
    window.press("The kitchen");
    window.gone("Actions of Basil");
    window.click("Basil");
    window.see("Actions of Basil");
    window.wait();
    assert!(window.harness.query_by_label("Hide the panel").is_none());
}

#[test]
fn a_mochi_with_nothing_on_its_desk_is_given_a_task() {
    let Some(core) = Core::paced("mochi-task", 0) else { return };
    let id = core.mochi("Olive", None);
    // One that is made asleep has not said who it is: nothing is in its conversation.
    let accounts = core.call::<accounts::List>(json!({}));
    let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
    let runs = json!({ "providerId": "echo", "accountId": account, "permissionMode": "default" });
    core.call::<Save>(json!({ "value": { "name": "Basil", "selection": runs, "status": "paused" } }));
    let mut window = core.window();
    let writes =
        |window: &Harness<App>| window.query_by_role(Role::MultilineTextInput).is_some_and(|field| field.is_focused());
    window.press("Olive, Done");
    window.see("Close Desk");
    window.see("Nothing on its desk yet.");
    // The box is out of sight then.
    window.click("Maximize the panel");
    window.until("the panel over all", |window| window.query_by_role(Role::MultilineTextInput).is_none());
    window.click("Give it a task");
    window.until("the box with the keyboard", writes);
    window.write("/say Painted.");
    window.see("Painted.");
    // What is on its desk takes the place of the button.
    let followed = core.conversation("The kitchen", "/say Clean.");
    core.call::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": followed, "watched": true }));
    window.see("Take The kitchen off its desk");
    window.gone("Give it a task");
    // The same over a conversation that is empty, until something is said there.
    window.press("Basil");
    window.click("Hide the panel");
    window.gone("Close Desk");
    window.click("Give it a task");
    window.until("the box with the keyboard", writes);
    window.write("/say Weeded.");
    window.see("Weeded.");
    window.gone("Give it a task");
}

#[cfg(unix)]
impl Core {
    /// The windows that open from now on are those of a device that was let in, which is no owner of the machine.
    pub(super) fn takes_guests(&self) {
        let link = self.call::<devices::Pair>(json!({})).url;
        let (at, hello) = (format!("http://{}", self.address), reach::hello("a guest", &link));
        let session = self.runtime.block_on(Client::open(&at, &hello)).unwrap().1.session.unwrap();
        let path = self.folder.join("data/core.json");
        let mut said: Value = from_slice(&fs::read(&path).unwrap()).unwrap();
        said["token"] = json!(session.token);
        fs::write(path, said.to_string()).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_guest_gives_a_mochi_no_task() {
    let Some(core) = Core::paced("mochi-guest", 0) else { return };
    core.mochi("Olive", None);
    core.takes_guests();
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Nothing on its desk yet.");
    assert!(window.harness.query_by_label("Give it a task").is_none());
}

#[test]
fn a_person_takes_back_what_a_mochi_tidied() {
    // A pass begins after the one that runs, which has all of the first answer to say again.
    let Some(core) = Core::paced("mochi-night", 0) else { return };
    let id = core.mochi("Olive", None);
    let brain = || core.call::<GetBrain>(json!({ "agentId": id }));
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Copy");
    // What the pass after this answer says, and that of the night again.
    window.write("/pass SUMMARY: In order.\n<memory>\n# Printer\n- It is grey.\n</memory>");
    window.until("what it keeps of the answer", |_| brain().memory.contains("It is grey"));
    let more = json!({
        "agentId": id, "instructions": "", "memory": "# Printer\n- It is grey.\n- The ink is low.\n",
        "expectedRevision": brain().revision,
    });
    core.call::<SaveBrain>(more);
    // Its head changes as it goes from one thing to the next, and the button of its menu moves with it.
    window.wait();
    window.click("Actions of Olive");
    window.click("Brain");
    window.reach("Tidy now");
    window.until("the memory in order", |_| !brain().memory.contains("The ink is low"));
    window.reach("Undo");
    window.until("the memory as it was", |_| brain().memory.contains("The ink is low"));
    window.see("undone");
    window.gone("Undo");
}

#[test]
fn a_person_plans_what_a_mochi_does_alone_and_what_it_may() {
    let Some(core) = Core::paced("mochi-card", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    let own = |core: &Core| core.call::<Get>(json!({}));
    window.fill("Alone", "read\nsearch");
    window.until("the rights", |_| {
        own(&core).profiles[0].own.rights.as_ref().is_some_and(|rights| rights.alone == ["read", "search"])
    });
    window.reach("Add a routine");
    window.fill("What should it do?", "/say The news.");
    window.see("Every day at 9:00 AM");
    window.reach("Plan it");
    window
        .until("the routine", |_| own(&core).routines.iter().any(|one| one.prompt == "/say The news." && one.enabled));
    window.reach("Run now");
    window.until("its run", |_| own(&core).routines.iter().any(|one| one.last_outcome.is_some()));
    window.reach("Pause");
    window.until("its pause", |_| own(&core).routines.iter().any(|one| one.prompt == "/say The news." && !one.enabled));
    window.fill("Daily budget for its own wakes, in dollars", "2,5");
    window.until("the budget", |_| {
        let id = own(&core).profiles[0].id;
        core.call::<GetConfig>(json!({ "agentId": id })).daily_budget_usd == Some(2.5)
    });
}

#[test]
fn the_key_of_a_remote_access_is_shown_once() {
    let Some(core) = Core::paced("mochi-remote", 0) else { return };
    core.mochi("Olive", None);
    core.call::<api::settings::Set>(json!({ "remoteAccess": true }));
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    window.fill("Add remote access", "Hosted");
    window.reach("Add");
    window.reach("Hide token");
    window.gone("Hide token");
    let made = core.call::<Get>(json!({})).remote_accesses;
    assert_eq!(made.len(), 1);
    // Taken back, at the second press.
    window.reach("Remove");
    window.press("Remove");
    window.until("no access", |_| core.call::<Get>(json!({})).remote_accesses.is_empty());
}

#[test]
fn a_person_makes_a_mochi_and_approves_that_of_an_agent() {
    let Some(core) = Core::start("mochi-made") else { return };
    let thread: ThreadId = core.conversation("Help", "/say Hello.");
    let mut window = core.window();
    window.click("New mochi");
    window.see("Engine settings");
    window.press("New mochi");
    window.fill("Name", "Mira");
    window.reach("Create");
    window.see("Mira's settings");
    window.press("Help");
    window.see("Hello.");
    let card = core.call::<Create>(json!({ "threadId": thread, "name": "Ink", "domain": "The mail", "projects": [] }));
    window.see("This conversation asks to create the mochi Ink.");
    window.see("The mail");
    window.click("Decline");
    window.gone("Decline");
    drop(card);
    core.call::<Create>(json!({ "threadId": thread, "name": "Ink", "projects": [] }));
    window.see("Approve");
    // On the desk of another it is said without half of its answers: all of them are on the card.
    let mira = core.call::<Get>(json!({})).profiles.iter().find(|mochi| mochi.own.name == "Mira").unwrap().id;
    core.call::<PutOnDesk>(json!({ "agentId": mira, "watchThreadId": thread, "watched": true }));
    window.press("Mira, ");
    window.see("Actions of Mira");
    window.see("Take Help off its desk");
    assert!(window.harness.query_all_by_label_contains("Decline").next().is_none());
    window.click("Open Help");
    window.click("Approve");
    window.until("the new mochi", |_| core.call::<Get>(json!({})).profiles.iter().any(|mochi| mochi.own.name == "Ink"));
    window.gone("Approve");
    assert!(core.call::<questions::List>(json!({})).is_empty());
}
