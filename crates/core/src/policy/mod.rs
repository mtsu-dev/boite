//! What the administrator of this machine decided for everyone on it, which no switch of a person overrides.
//!
//! Their file is read whenever a [rule](rules) is asked for, so an edit counts at once, and the clients hear of it when
//! the system tells of it. A rule works in three places. It [closes](closing) methods, whoever calls them. The settings say what it
//! [decides](Rules::decided), so nothing that reads one has to know. And whatever reaches outside by itself
//! [asks](check) first.

mod rules;
mod says;

use crate::{
    App, announcements, builds, contacts, desktop,
    error::{Result, log},
    mcp, mochis, providers,
    router::{Ctx, Routes},
    settings,
};
use api::policy::{Changed, Get, Policy, Rule};
use api::telemetry::Mode;
use host::{Changes, task::spawn_blocking};
use std::{
    convert::Infallible,
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};
use tokio::{sync::Notify, task::block_in_place, time::timeout};

pub use rules::{Rules, read};

const CLOSED: &[(&str, Rule)] = &[
    ("agents.mail.access", Rule::MailTriggers),
    ("agents.mail.client", Rule::MailTriggers),
    ("agents.mail.connect", Rule::MailTriggers),
    ("agents.mail.plan", Rule::MailTriggers),
    ("browser.command", Rule::AgentBrowser),
    ("browser.hostAttach", Rule::AgentBrowser),
    ("browser.hostReply", Rule::AgentBrowser),
    ("browser.importCookies", Rule::AgentBrowser),
    ("browser.remoteFrame", Rule::AgentBrowser),
    ("browser.remoteInput", Rule::AgentBrowser),
    ("browser.remotePasskeyCancel", Rule::AgentBrowser),
    ("browser.remoteSelection", Rule::AgentBrowser),
    ("browser.remoteStream", Rule::AgentBrowser),
    ("browser.remoteWatch", Rule::AgentBrowser),
    ("contacts.grant", Rule::NetworkContacts),
    ("contacts.invite", Rule::NetworkContacts),
    ("contacts.join", Rule::NetworkContacts),
    ("contacts.message", Rule::NetworkContacts),
    ("contacts.sendHuman", Rule::NetworkContacts),
    ("desktop.point", Rule::AgentDesktop),
    ("desktop.run", Rule::AgentDesktop),
    ("desktop.start", Rule::AgentDesktop),
    ("desktop.tool", Rule::AgentDesktop),
    ("diagnostics.issue", Rule::IssueReports),
    ("group.create", Rule::NetworkGroups),
    ("group.invite", Rule::NetworkGroups),
    ("group.join", Rule::NetworkGroups),
    ("group.ticket", Rule::NetworkGroups),
    ("plugins.inspect", Rule::PluginsInstall),
    ("push.subscribe", Rule::NetworkPush),
    ("push.test", Rule::NetworkPush),
    ("quotas.reset", Rule::QuotaReads),
    ("speech.configure", Rule::Dictation),
    ("speech.install", Rule::Dictation),
    ("speech.streamStart", Rule::Dictation),
    ("speech.transcribe", Rule::Dictation),
    ("speech.warm", Rule::Dictation),
    ("subscriptionProxy.logo", Rule::Gateway),
    ("subscriptionProxy.quotas", Rule::Gateway),
    ("tailscale.enable", Rule::NetworkTailscaleServe),
    ("telemetry.export", Rule::Analytics),
    ("telemetry.retryForget", Rule::Analytics),
    ("threads.linkPullRequest", Rule::PullRequests),
    ("threads.watchPullRequest", Rule::PullRequests),
];

/// What writes the file does it in several steps, and half a file allows nothing.
const SETTLE: Duration = Duration::from_millis(100);
/// How often the file is read all the same, where the system tells of each edit.
const TOLD: Duration = Duration::from_secs(300);
/// How long until an edit counts that the system does not tell of: behind a link, or on the disk of another machine.
const UNTOLD: Duration = Duration::from_secs(20);
/// How long until what could not follow from an edit is tried again.
const AGAIN: Duration = Duration::from_secs(3);

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|Ctx { app, .. }, _| async move { spawn_blocking(move || look(app)).await? });
}

/// Follows the file for as long as the core runs.
pub fn start(app: &'static App) {
    app.policy_followed.lock().complain();
    let (told, deaf) = (Arc::new(Notify::new()), Arc::new(AtomicBool::new(false)));
    for file in rules::places() {
        let (tell, deaf) = (told.clone(), deaf.clone());
        thread::spawn(move || {
            let error = listen(&file, &tell).unwrap_err();
            deaf.store(true, Relaxed);
            tell.notify_one();
            log!("{}: an edit counts after {} s: {error}", file.display(), UNTOLD.as_secs());
        });
    }
    host::task::spawn(async move {
        loop {
            let is_told = !deaf.load(Relaxed) && block_in_place(|| rules::places().all(|file| host::is_told(&file)));
            let mut wait = if is_told { TOLD } else { UNTOLD };
            if let Err(error) = block_in_place(|| look(app)) {
                log!("the policy of this machine: {error:?}");
                wait = AGAIN;
            }
            let _ = timeout(wait, told.notified()).await;
        }
    });
}

/// Tells of each change of a file. Neither it nor its folder has to be there: until then the nearest folder above is the
/// one that tells.
fn listen(file: &Path, told: &Notify) -> io::Result<Infallible> {
    loop {
        let changes = nearest(file, Changes::of)?;
        // Whatever was done before it listened was not told.
        told.notify_one();
        // It cannot go on where the folder itself went, and then another one is the nearest.
        let _ = changes.wait();
        thread::sleep(SETTLE);
    }
}

/// Listens to the nearest folder of a file that is there.
fn nearest(file: &Path, listen: impl Fn(&Path) -> io::Result<Changes>) -> io::Result<Changes> {
    let find = || file.ancestors().skip(1).find(|folder| folder.is_dir());
    let mut folder = find();
    loop {
        let changes = listen(folder.ok_or(io::ErrorKind::NotFound)?);
        // A nearer one that came before this one was listened to is told by nobody, and this one may have gone.
        let now = find();
        if now == folder {
            return changes;
        }
        folder = now;
    }
}

/// Reads the file. When it says something new, the clients are told, and all that follows from it is done.
fn look(app: &'static App) -> Result<Policy> {
    // Whoever looks meanwhile waits for how it went, or would take what fails here for done.
    let mut followed = app.policy_followed.lock();
    let now = read();
    if now != *followed {
        now.complain();
        // The new rules are in force all the same. What follows from them is tried again at the next look.
        follow(app, &followed, &now)?;
        followed.clone_from(&now);
    }
    Ok(now.told())
}

fn follow(app: &'static App, before: &Rules, now: &Rules) -> Result<()> {
    providers::reload(app)?;
    app.telemetry.ruled();
    app.write(|tx| {
        tx.emit(&Changed(now.told()));
        announcements::ruled(tx)?;
        contacts::catch_up(tx)?;
        tx.then(contacts::switched);
        tx.then(builds::look_again);
        if now.forbids(Rule::AgentDesktop) {
            tx.then(desktop::computer::end_all);
            tx.then(desktop::pointer::stop_all);
        }
        settings::ruled(tx, before, now)?;
        mochis::mail::look_again(tx)
    })?;
    if before.forbids(Rule::Mcp) != now.forbids(Rule::Mcp) {
        mcp::ruled(app);
    }
    Ok(())
}

/// The most that may be told of how Boite is used.
pub fn analytics() -> Option<Mode> {
    read().analytics()
}

pub fn forbids(rule: Rule) -> bool {
    read().forbids(rule)
}

/// Refuses what a rule forbids.
pub fn check(rule: Rule) -> Result<()> {
    let rules = read();
    if rules.forbids(rule) { Err(rules.refusal(rule)) } else { Ok(()) }
}

/// Refuses a gateway at an address that a rule does not allow.
pub fn check_gateway(address: &str) -> Result<()> {
    let rules = read();
    match rules.gateway(address) {
        Some(rule) => Err(rules.refusal(rule)),
        None => Ok(()),
    }
}

/// Refuses to have a recording leave this machine. Dictation that is off and dictation that stays here both do.
pub fn check_sound() -> Result<()> {
    let rules = read();
    let is_kept = rules.speaks_of(Rule::Dictation);
    if is_kept { Err(rules.refusal_of("Dictation with a service", Rule::Dictation)) } else { Ok(()) }
}

/// The rule that closes a method, whoever calls it. A method whose rule depends on what is asked for asks by itself.
pub fn closing(method: &str) -> Option<Rule> {
    CLOSED.iter().find(|(name, _)| *name == method).map(|(_, rule)| *rule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process, sync::mpsc::channel};

    #[test]
    fn a_folder_that_comes_just_before_it_listens_is_heard() {
        let root = env::temp_dir().join(format!("boite-policy-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let (folder, file) = (root.join("etc"), root.join("etc/policy.json"));
        let (place, (tell, told)) = (file.clone(), channel());
        thread::spawn(move || {
            let comes = |found: &Path| {
                fs::create_dir_all(&folder)?;
                Changes::of(found)
            };
            let changes = nearest(&place, comes).unwrap();
            tell.send("listens").unwrap();
            changes.wait().unwrap();
            tell.send("heard").unwrap();
        });
        let next = || told.recv_timeout(Duration::from_secs(10));
        assert_eq!(next(), Ok("listens"));
        fs::write(&file, "{}").unwrap();
        assert_eq!(next(), Ok("heard"), "nobody told of the file");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn every_closed_method_is_one_of_ours() {
        let routes = crate::methods::routes();
        for (method, rule) in CLOSED {
            assert_eq!(routes.closed_by(method), Some(*rule), "{method}");
        }
    }
}
