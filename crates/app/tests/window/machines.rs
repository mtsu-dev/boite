//! A window that speaks to two machines or more, each with a real core.

use super::{
    Core, Window,
    composer::{give, send_with},
    opens_at, program, run,
    told::Desk,
    unlost::types,
};
use api::{Empty, ThreadId, devices, group, threads::Archive};
use app::notices::Heard;
use client::Client;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, NodeT, Queryable};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

/// What stands before a core, for the window to go through.
#[derive(Default)]
pub(super) struct Door {
    pub is_shut: AtomicBool,
    /// What the core says is lost on its way, as on a line that is about to be cut.
    pub is_deaf: AtomicBool,
    through: Mutex<Vec<TcpStream>>,
}

impl Door {
    /// Ends what goes through, as a line that is cut for an instant.
    pub(super) fn cuts(&self) {
        self.through.lock().unwrap().drain(..).for_each(|line| drop(line.shutdown(Shutdown::Both)));
    }
}

impl Core {
    /// Puts this machine in the group of another one, as the page of the machines does it.
    pub(super) fn joins(&self, other: &Self) {
        let link = other.runtime.block_on(other.client.call::<group::AddDevice>(&Empty {})).unwrap().url;
        self.runtime.block_on(self.client.call::<group::Join>(&group::JoinParams { invite: link })).unwrap();
    }

    /// The person of this window calls another machine that, since before it opened.
    pub(super) fn calls(&self, other: &Self, name: &str) {
        let id = other.runtime.block_on(other.client.call::<group::Get>(&Empty {})).unwrap().unwrap().own;
        let path = self.folder.join("data/window.json");
        let mut kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        kept["machines"][id] = json!({ "name": name });
        fs::write(path, kept.to_string()).unwrap();
    }

    /// Starts again where it was.
    pub(super) fn returns(&mut self) {
        let port = self.address.rsplit(':').next().unwrap();
        let child = run(&program().unwrap(), &self.folder, port, 0, Vec::new());
        self.child = child.unwrap_or_else(|said| panic!("it did not come back:\n{said}"));
        (self.address, self.token) = opens_at(&self.folder);
        let at = format!("http://{}", self.address);
        self.client = self.runtime.block_on(Client::connect(&at, &self.token, "test")).unwrap().0;
    }

    /// Who has a key of this machine.
    fn guests(&self) -> Vec<api::SessionId> {
        let all = self.runtime.block_on(self.client.call::<devices::List>(&Empty {})).unwrap();
        all.into_iter().map(|one| one.id).collect()
    }

    /// The keys that this machine gave are worth nothing any longer. It gives others when its network changes, and may
    /// have none at that moment.
    pub(super) fn sends_all_away(&self) {
        for session_id in self.guests() {
            let params = devices::RevokeParams { session_id };
            self.runtime.block_on(self.client.call::<devices::Revoke>(&params)).unwrap();
        }
    }

    /// Puts a door before this core. While it is shut, this core has what is for the other machines, and refuses it as
    /// each of them refuses what is for another.
    pub(super) fn guarded(&self) -> Arc<Door> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let path = self.folder.join("data/core.json");
        let mut said: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        (said["host"], said["port"]) = (json!("127.0.0.1"), json!(listener.local_addr().unwrap().port()));
        fs::write(path, said.to_string()).unwrap();
        let (door, core) = (Arc::new(Door::default()), self.address.clone());
        let own = door.clone();
        thread::spawn(move || {
            for window in listener.incoming().flatten() {
                own.through.lock().unwrap().extend(window.try_clone());
                let (core, own) = (core.clone(), own.clone());
                thread::spawn(move || pass(window, &core, &own));
            }
        });
        door
    }
}

/// Passes on what the window and the core say to each other.
fn pass(mut window: TcpStream, core: &str, door: &Arc<Door>) -> io::Result<()> {
    let mut core = TcpStream::connect(core)?;
    let (mut asks, mut line) = (BufReader::new(window.try_clone()?), String::new());
    asks.read_line(&mut line)?;
    if let Some((before, path)) = line.split_once("/group/relay/").filter(|_| door.is_shut.load(Relaxed)) {
        line = format!("{before}/{}", path.split_once('/').unwrap().1);
    }
    core.write_all(line.as_bytes())?;
    let (mut answers, door, mut said) = (core.try_clone()?, door.clone(), [0; 4096]);
    thread::spawn(move || {
        while let Ok(count @ 1..) = answers.read(&mut said) {
            if !door.is_deaf.load(Relaxed) && window.write_all(&said[..count]).is_err() {
                break;
            }
        }
        window.shutdown(Shutdown::Both)
    });
    io::copy(&mut asks, &mut core)?;
    core.shutdown(Shutdown::Both)
}

impl Desk {
    /// Presses on the notice that has this in it, as a person does.
    fn takes(&self, text: &str) {
        let to = self.shown().into_iter().find(|notice| format!("{}: {}", notice.title, notice.body).contains(text));
        self.hears(Heard::Pressed(to.expect("a notice").to));
    }
}

#[test]
fn a_person_goes_to_a_conversation_of_another_machine_and_back() {
    let Some(core) = Core::paced("two", 0) else { return };
    let Some(other) = Core::paced("two-other", 0) else { return };
    core.joins(&other);
    core.rests(core.conversation("Here", "Hello from here"));
    let desk = Desk::default();
    let mut window = core.window_of(|app| desk.put(app));
    window.click("Here");
    window.see("Hello from here");
    // Nothing waits here: the count is that of both.
    let there = other.conversation("There", "/ask Which one there?");
    window.until("the question of the other", |_| desk.counts() == Some(1));
    window.until("its notice", |_| desk.told().iter().any(|told| told.contains("Which one there?")));
    desk.takes("Which one there?");
    window.see("Which one there?");
    assert!(window.harness.query_by_label_contains("Hello from here").is_none(), "one conversation is on screen");
    // It answers there, by the window of this computer.
    window.click("Skip question");
    window.until("the end of the question", |_| desk.counts() == Some(0));
    other.rests(there);
    window.key(Modifiers::ALT, Key::ArrowLeft);
    window.see("Hello from here");

    // What opens the other machine is kept for the next time, and for nobody else.
    let id = fs::read_dir(core.folder.join("data/machines")).unwrap().next().unwrap().unwrap().path();
    let key = id.join("key");
    assert!(key.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(!desk.shown().is_empty() && !format!("{:?}", desk.shown()).contains(&fs::read_to_string(key).unwrap()));
}

/// What names a conversation says nothing of the machine it is on: a card that a turn failed, a link in an answer.
#[test]
fn a_conversation_opens_on_the_machine_that_has_it() {
    let Some(core) = Core::paced("whose", 0) else { return };
    let Some(other) = Core::paced("whose-other", 0) else { return };
    core.joins(&other);
    let there = other.conversation("Garden", "The roses of the other machine");
    other.rests(there);
    let (away, gone) = (other.conversation("Attic", "What was put away there"), ThreadId::new());
    other.rests(away);
    other.does::<Archive>(json!({ "threadId": away, "archived": true }));
    core.rests(
        core.conversation("Here", &format!("[Over there]({there}), [in the attic]({away}) or [nowhere]({gone})")),
    );
    let mut window = core.window();
    window.click("Here");
    window.see("Over there");
    window.see("Garden");
    other.conversation("Breaks", "/fail The oven is cold");
    window.click("Open conversation");
    window.gone("Open conversation");
    window.see("The oven is cold");
    window.key(Modifiers::ALT, Key::ArrowLeft);
    window.follow("Over there");
    window.see("The roses of the other machine");
    window.key(Modifiers::ALT, Key::ArrowLeft);
    // The list has none of what was put away: that machine is asked.
    window.follow("in the attic");
    window.see("What was put away there");
    window.key(Modifiers::ALT, Key::ArrowLeft);

    // One that no machine has says so, and does not look as if it was still to come.
    window.follow("nowhere");
    for _ in 0..2 {
        window.see("This conversation did not open");
        window.see("It is no longer on this machine.");
        assert!(window.harness.query_by_label_contains("unknown thread").is_none(), "it is said once, in words");
        window.click("Retry");
    }
    window.key(Modifiers::ALT, Key::ArrowLeft);
    window.see("Over there");
}

#[test]
fn a_machine_that_is_off_holds_nothing_up() {
    let Some(core) = Core::paced("off", 0) else { return };
    let Some(other) = Core::paced("off-other", 0) else { return };
    core.joins(&other);
    core.rests(core.conversation("Here", "Hello from here"));
    drop(other);
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.ask("Still quick");
}

#[test]
fn the_list_has_what_every_machine_has() {
    let Some(core) = Core::paced("all", 0) else { return };
    let Some(other) = Core::paced("all-other", 0) else { return };
    let Some(third) = Core::paced("all-third", 0) else { return };
    core.joins(&other);
    third.joins(&other);
    for (core, name, count) in [(&core, "Garden", 0), (&other, "Cellar", 0), (&third, "Shed", 1)] {
        core.quiet(name, count);
    }
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "Hello from there"));
    core.calls(&other, "Attic");
    core.calls(&third, "Boat");
    let mut window = core.window();
    for name in ["Garden", "Cellar", "Shed", "Here", "There"] {
        window.see(name);
    }
    // Two projects have one name: each says where it is.
    window.see("Attic");
    window.click("Here");
    window.see("Hello from here");
    // The one that was spoken to last is above.
    window.key(Modifiers::ALT, Key::ArrowUp);
    window.see("Hello from there");
    window.ask("And this goes there");
    assert!(core.threads().iter().all(|thread| thread.title != "There"));

    // One machine alone, then all of them again.
    window.click("Machines");
    window.take(Role::CheckBox, "Attic: Connected");
    window.gone("Garden");
    window.gone("Shed");
    window.see("Cellar");
    window.click("Machines");
    window.take(Role::CheckBox, "All machines");
    window.see("Garden");
    window.see("Shed");
}

/// A prompt and its answer, and not the button of the prompt.
fn said(text: &str) -> By<'_> {
    By::new().role(Role::Label).label_contains(text)
}

#[test]
fn a_machine_that_goes_away_says_so_and_comes_back() {
    let Some(core) = Core::paced("away", 0) else { return };
    let Some(mut other) = Core::paced("away-other", 0) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "Hello from there"));
    let mut window = core.window();
    window.click("There");
    window.see("Hello from there");
    other.stop();
    window.see("Attic is offline");
    window.see("Reconnect: Attic");
    window.until("what becomes of a message", |window| {
        window.get_by_role(Role::MultilineTextInput).accesskit_node().placeholder() == Some("Sends when Attic is back")
    });
    // What is sent meanwhile waits over the box, where the person can still think again.
    window.write("Not this one");
    window.see("Waiting for Attic");
    window.click("Delete this pending message");
    window.gone("Waiting for Attic");
    window.write("Sent from the tunnel");
    window.see("Waiting for Attic");
    assert_eq!(window.text(), "");
    // A file waits as the words do.
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    give(&mut window, &core, "notes.md");
    types(&mut window, "Read them");
    send_with(&mut window, "notes.md");
    window.see("Read them");
    // What was said stays, and the first one goes on.
    window.see("Hello from there");
    window.click("Here");
    window.ask("Still here");
    // What a person asks of it is refused aloud, and what the window asks by itself is not.
    window.click("There");
    window.click("Mark done");
    window.see("connection to Boite");
    window.click("Close");
    window.gone("Close");
    // One that begins a conversation is with those that wait to be sent, or on the screen when it leaves no trace.
    window.key(Modifiers::COMMAND, Key::N);
    window.see("Project: site");
    window.write("A new one");
    window.see("A new one");
    window.click("Project: site");
    // Those of the machine in front come first.
    let drafts = || By::new().role(Role::Button).label("Drafts");
    window.hit("its drafts", |window| window.query_all(drafts()).next().map(|line| line.rect()));
    window.see("Project: Drafts");
    window.click("Incognito");
    window.see("are erased when you leave it");
    window.at_the_box();
    window.write("Between us");
    window.until("what was sent", |window| window.query_all(said("Between us")).count() == 1);
    window.wait();
    assert_eq!(window.harness.query_all(said("Between us")).count(), 1, "nobody can answer it");
    // The card over the page says that it is away already.
    assert!(window.harness.query_by_label_contains("connection to Boite").is_none());
    other.returns();
    window.until("the machine again", |window| window.query_all_by_label_contains("Attic is offline").next().is_none());
    window.until("its answer", |window| window.query_all(said("Between us")).count() == 2);
    window.until("the new one", |_| other.threads().iter().any(|thread| thread.title.contains("A new one")));
    window.click("There");
    window.until("what was sent, and its answer", |window| window.query_all(said("Sent from the tunnel")).count() == 2);
    window.until("the file with its words", |window| {
        ["Read them", "notes.md"].iter().all(|said| window.query_all_by_label_contains(said).next().is_some())
    });
    window.gone("Stop");
    window.ask("Back again");
    assert!(window.harness.query_by_label_contains("Not this one").is_none());
}

/// What was on its way when it was cut can be refused. What a person asks after that is done once the line is back.
#[test]
fn what_is_asked_while_the_line_is_cut_waits_for_it() {
    let Some(core) = Core::paced("cut", 0) else { return };
    let door = core.guarded();
    let mut window = core.window();
    window.page("General");
    let was = core.settings().async_questions;
    window.flip("Let agents ask without stopping");
    window.holds("the first change", || core.settings().async_questions != was);
    let mut refused = 0;
    for _ in 0..5 {
        let was = core.settings().async_questions;
        door.cuts();
        // The window heard of it, and is not back yet.
        thread::sleep(Duration::from_millis(100));
        window.flip("Let agents ask without stopping");
        let changes = |window: &mut Window| {
            window.wait();
            core.settings().async_questions != was
        };
        refused += usize::from(!(0..10).any(|_| changes(&mut window)));
    }
    assert!(refused < 3, "{refused} of 5 were refused");
}

#[test]
fn a_machine_that_ended_its_keys_lets_this_one_in_again_by_itself() {
    let Some(core) = Core::paced("lost", 0) else { return };
    let Some(other) = Core::paced("lost-other", 0) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    other.rests(other.conversation("There", "Hello from there"));
    let mut window = core.window();
    window.click("There");
    window.see("Hello from there");
    let before = other.guests();
    other.sends_all_away();
    window.write("In the meantime");
    // As when its address changes. The two are still of one group, and nobody has anything to do.
    window.until("a new key", |_| other.guests().iter().any(|guest| !before.contains(guest)));
    window.until("what was sent, and its answer", |window| window.query_all(said("In the meantime")).count() == 2);
    window.gone("Stop");
    window.ask("In again");
}
