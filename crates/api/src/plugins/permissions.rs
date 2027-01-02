//! What a plugin may ask its person for, and the methods and events that each of those opens to it.
//!
//! The lists are those of `packages/contracts/src/plugins.ts`, which a test holds them to.

use serde::{Deserialize, Serialize};

/// Declares the permissions: what each is called, the methods it opens and the events it lets a plugin hear.
macro_rules! permissions {
    ($($(#[$doc:meta])* $name:ident = $wire:literal, $methods:literal, $events:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Permission {$(
            $(#[$doc])*
            #[serde(rename = $wire)]
            $name,
        )+}

        impl Permission {
            pub const ALL: &[Self] = &[$(Self::$name),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$name => $wire,)+ }
            }

            pub fn methods(self) -> impl Iterator<Item = &'static str> {
                match self { $(Self::$name => $methods,)+ }.split_whitespace()
            }

            pub fn events(self) -> impl Iterator<Item = &'static str> {
                match self { $(Self::$name => $events,)+ }.split_whitespace()
            }
        }
    };
}

permissions! {
    /// Every conversation of every project, and what waits in them.
    ThreadsRead = "threads.read",
        "projects.list threads.list threads.archived threads.listChanges threads.get threads.capabilities drafts.images
         threads.stats threads.subscribe threads.unsubscribe threads.search threads.pullRequest threads.pullRequests
         threads.pullRequestReview threads.pullRequestFiles messages.list messages.find messages.toolOutput
         messages.toolPart messages.thinking messages.attachment artifacts.read artifacts.viewBlock composer.list composer.asset.get
         permissions.list questions.list",
        "thread.created thread.updated thread.removed thread.commands thread.background thread.btw thread.load
         thread.activity thread.suggestion turn.started turn.switched turn.finished turn.toolCompleted message.started
         message.delta message.part message.completed message.truncated message.restored permission.requested
         permission.resolved question.asked question.answered composer.updated threads.pullRequestsChanged";
    /// Has agents work, with a prompt that its person did not write.
    ThreadsWrite = "threads.write",
        "threads.create threads.update threads.retitle threads.archive threads.remove threads.restore threads.pin
         threads.snooze threads.markRead threads.move threads.moveCancel threads.recoverFolder threads.fork
         threads.rewind threads.unrewind threads.mergeBack threads.compact threads.btw threads.btw.cancel
         threads.btw.fork threads.activity.set threads.activity.control threads.unwatchPullRequest turns.start
         turns.steer turns.stop turns.recover turns.resume turns.cancelRetry composer.asset.put drafts.expect
         drafts.prepare drafts.release attachments.upload attachments.release",
        "";
    ProjectsRead = "projects.read",
        "projects.icon projects.files brain.commands projects.categories",
        "project.added project.removed project.updated project.categories";
    ProjectsWrite = "projects.write",
        "projects.add projects.archive projects.rename projects.drafts projects.addCategory projects.renameCategory
         projects.removeCategory projects.orderCategories projects.setCategory",
        "";
    TodosRead = "todos.read", "todos.list", "todos.updated";
    TodosWrite = "todos.write", "todos.add todos.update todos.remove", "";
    /// The mochis, and what conversations have others do.
    AgentsRead = "agents.read",
        "agents.snapshot agents.runtime.get agents.brain.get agents.picture.get delegation.get delegation.result
         delegation.wait workflows.list workflows.get workflows.templates.list council.list council.get
         collaboration.get collaboration.directory",
        "agents.changed delegation.changed workflows.changed collaboration.changed council.changed";
    AgentsWrite = "agents.write",
        "agents.open agents.event delegation.send delegation.stop workflows.control council.post council.closeRound
         council.stop",
        "";
    FilesRead = "files.read",
        "git.status git.diff files.changes files.changeDiff files.list files.read projects.browse",
        "";
    /// Answers in place of its person, also when an agent asks whether it may.
    QuestionsWrite = "questions.write",
        "permissions.answer questions.answer questions.openPage questions.skip",
        "";
    /// What the browser of an agent, a phone or a window shows.
    ScreensRead = "screens.read",
        "browser.remoteFrame browser.remoteStream browser.remoteSelection browser.remoteStatus devices.list
         devices.sessions devices.frame devices.screenshot devices.stream windows.list windows.frame
         screens.list screens.stream",
        "browser.remoteChanged devices.changed windows.changed screens.changed";
    ScreensWrite = "screens.write",
        "browser.remoteInput browser.remotePasskeyCancel devices.input devices.open devices.close devices.clipboard
         windows.close screens.take screens.input screens.release",
        "";
    /// How this machine is doing, and what is left of the plans.
    StatusRead = "status.read",
        "resources.usage resources.machine scheduler.get usage.get usage.history quotas.list subscriptionProxy.quotas
         subscriptionProxy.logo providers.list settings.get keybindings.get",
        "scheduler.updated quotas.updated quotas.progress quotas.alerted subscriptionProxy.quotasUpdated
         settings.updated keybindings.updated providers.updated providers.installProgress providers.probed
         providers.catalogsDropped";
    Reveal = "ui.reveal", "ui.reveal", "";
    /// Runs its script in the window of the app, where it can do what the app can.
    Interface = "ui", "", "";
}

/// Some of them, small enough to go with every request of a plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions(u16);

impl Permissions {
    pub fn has(self, one: Permission) -> bool {
        self.0 & (1 << one as u16) != 0
    }

    pub fn iter(self) -> impl Iterator<Item = Permission> {
        Permission::ALL.iter().copied().filter(move |one| self.has(*one))
    }

    /// Those that let a plugin hear an event.
    pub fn hearing(event: &str) -> Self {
        Permission::ALL.iter().copied().filter(|one| one.events().any(|name| name == event)).collect()
    }

    pub fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl FromIterator<Permission> for Permissions {
    fn from_iter<I: IntoIterator<Item = Permission>>(all: I) -> Self {
        Self(all.into_iter().fold(0, |sum, one| sum | 1 << one as u16))
    }
}

/// The permission that opens a method.
pub fn opening(method: &str) -> Option<Permission> {
    Permission::ALL.iter().copied().find(|one| one.methods().any(|name| name == method))
}

/// Why no plugin ever gets to something, whatever it asks for.
pub fn closed(name: &str) -> Option<&'static str> {
    let is_it = |closed: &str| match closed {
        "shared" => name.strip_prefix("shared").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase())),
        _ if closed.ends_with('.') => name.starts_with(closed),
        _ => name == closed,
    };
    CLOSED.iter().find(|(closed, _)| is_it(closed)).map(|(_, why)| *why)
}

/// A name that ends with a dot is the start of many.
pub const CLOSED: &[(&str, &str)] = &[
    ("panelApps.", "panel app code, state and source grants are private"),
    ("incidents.", "private project reports and their history are outside conversation permissions"),
    ("design.", "project artboards and their review comments are outside the conversation permissions"),
    ("attachments.begin", "only the owner and paired devices can reserve disk space for large attachments"),
    ("attachments.append", "only the owner and paired devices can write large attachments to disk"),
    ("attachments.cancel", "only the connection that started a large attachment can discard it"),
    ("agents.trigger.", "only the owner configures a mochi's triggers and receives webhook credentials"),
    (
        "agents.mail.",
        "a mochi's mailboxes connect only on the owner's card, and their OAuth clients and tokens stay in the core",
    ),
    (
        "agents.checkpoints",
        "a mochi's checkpoints are for the owner and their paired devices; no plugin permission opens them yet",
    ),
    (
        "agents.notebooks.list",
        "a mochi's notebooks, the detail of its memory, are for the owner and their paired devices; no plugin permission opens them for now",
    ),
    (
        "agents.notebook.get",
        "a mochi's notebooks, the detail of its memory, are for the owner and their paired devices; no plugin permission opens them for now",
    ),
    (
        "agents.domains.list",
        "a merged mochi's domains are read from its notebooks, which are for the owner and their paired devices",
    ),
    ("agents.open.list", "a mochi's open list is for the owner and their paired devices"),
    ("agents.tidy.notes", "the notes of a mochi's nightly tidies are for the owner and their paired devices"),
    (
        "agents.settings.apply",
        "a mochi's setting card is for the owner and their paired devices to apply; no plugin permission opens it",
    ),
    ("accounts.", "the agents' sign-ins and their settings are the owner's"),
    ("drafts.media", "only the owner and paired devices can query the media formats of an account and model"),
    ("quotas.alert", "an account's alert thresholds are the owner's account settings"),
    ("providers.probe", "it starts an agent with the owner's login"),
    ("providers.install", "installing an agent runs its installer on this machine"),
    ("providers.update", "updating an agent runs its installer on this machine"),
    ("providers.uninstall", "removing an agent is the owner's"),
    ("subscriptionProxy.setEnabled", "it routes the owner's provider traffic"),
    ("usage.thread", "a conversation's per-turn usage is for the owner and their paired devices"),
    ("whips.", "a crack is the person's own gesture in the app, and the tally names their conversations"),
    ("secrets.", "secrets reach only the agent that asked for one"),
    ("secret.", "secrets reach only the agent that asked for one"),
    ("plugins.", "installing, removing, granting, turning off and setting up plugins is the owner's"),
    ("core.", "updating, restarting and stopping Boite and the app is the owner's"),
    (
        "policy.",
        "policies hold the owner's machines to an administrator's rules, which a plugin neither reads nor changes",
    ),
    ("sessions.", "pairing a device is the owner's"),
    ("pairing.", "pairing a device is the owner's"),
    ("group.", "the machines of the group and their pairing are the owner's"),
    ("push.", "notifications belong to the device that subscribed"),
    ("client.", "each app's language and experiments are its own"),
    ("threads.focus", "which conversation the person is looking at decides their notifications"),
    (
        "threads.previewAccountSwitch",
        "the owner's clients confirm account changes and can preview whether a saved provider session will resume",
    ),
    ("threads.moveMachines", "destination machine and project selection belongs to the owner and paired devices"),
    (
        "threads.moveToMachine",
        "only the owner and paired devices can send a conversation and Git work to another machine",
    ),
    ("threads.moveMachineCancel", "the owner and paired devices manage cross-machine transfers"),
    ("thread.progress", "the live progress feed publishes provider activity and timing for the owner's clients"),
    ("projects.git", "an on-demand Git probe of a local project can start work on the host"),
    ("speech.", "the microphone belongs to the person speaking to the app"),
    ("composer.listPage", "paged sync of the owner's drafts and queued inputs belongs to the owner's clients"),
    ("composer.get", "point reads of in-progress composer records belong to the owner's client sync protocol"),
    (
        "composer.revision",
        "composer revision hints are for clients that can fetch the revised record through composer.get",
    ),
    (
        "composer.put",
        "a queued line goes out as the owner's own; a plugin sends with turns.start or turns.steer, which name it",
    ),
    ("diagnostics.report", "the app reports its own errors"),
    ("windows.consent", "only the owner lets an agent see a window"),
    ("contacts.", "a contact letter speaks as the owner to another person"),
    ("announcements.", "messages from the Boite team and their read marks are for the owner and their paired devices"),
    ("shared", "a shared project is open to the people it is shared with, not to plugins"),
];
