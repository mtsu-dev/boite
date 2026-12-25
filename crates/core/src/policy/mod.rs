//! What the administrator of this machine decided for everyone on it, which no switch of a person overrides.
//!
//! Their file is read whenever a [rule](rules) is asked for, so an edit counts at once, and the clients hear of it a
//! moment later. A rule works in three places. It [closes](closing) methods, whoever calls them. The settings say what it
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
use std::{mem, time::Duration};
use tokio::{
    task::{block_in_place, spawn_blocking},
    time::sleep,
};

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
    ("subscriptionProxy.quotas", Rule::Gateway),
    ("tailscale.enable", Rule::NetworkTailscaleServe),
    ("telemetry.export", Rule::Analytics),
    ("telemetry.retryForget", Rule::Analytics),
    ("threads.linkPullRequest", Rule::PullRequests),
    ("threads.watchPullRequest", Rule::PullRequests),
];

/// How long until the clients hear of an edit that nobody asked about.
const EVERY: Duration = Duration::from_secs(3);

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|Ctx { app, .. }, _| async move { spawn_blocking(move || look(app)).await? });
}

/// Follows the file for as long as the core runs.
pub fn start(app: &'static App) {
    app.policy_followed.lock().complain();
    tokio::spawn(async move {
        loop {
            sleep(EVERY).await;
            if read() != *app.policy_followed.lock()
                && let Err(error) = block_in_place(|| look(app))
            {
                log!("the policy of this machine: {error:?}");
            }
        }
    });
}

/// Reads the file. When it says something new, the clients are told, and all that follows from it is done.
fn look(app: &'static App) -> Result<Policy> {
    let now = read();
    let before = mem::replace(&mut *app.policy_followed.lock(), now.clone());
    if now != before {
        now.complain();
        if let Err(error) = follow(app, &before, &now) {
            // The new rules are in force all the same. What follows from them is tried again at the next look.
            *app.policy_followed.lock() = before;
            return Err(error);
        }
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

    #[test]
    fn every_closed_method_is_one_of_ours() {
        let routes = crate::methods::routes();
        for (method, rule) in CLOSED {
            assert_eq!(routes.closed_by(method), Some(*rule), "{method}");
        }
    }
}
