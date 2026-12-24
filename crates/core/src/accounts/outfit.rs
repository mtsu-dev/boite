//! What an agent starts with to work for an account.

use super::{linked, prepare, share::usual};
use crate::{
    App,
    error::Result,
    gateway, opencode,
    providers::{Provider, behind, models, pi},
    store::{Db, Tx},
    token,
};
use agents::{Env, Protocol, Session};
use api::{ThreadId, accounts::Account, threads::Thread};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// The agents that count what a conversation costs from zero again when another process goes on with it.
const COUNTS_ANEW: &str = "accounts.countsAnew";

/// Of a session, its program, its arguments and its folder are said here.
pub fn outfit(app: &App, db: &Db, account: &Account, session: Session) -> Result<(Protocol, Session, Env)> {
    let provider = app.providers.get(&account.provider_id)?;
    let is_linked = linked::is_it(account);
    let (protocol, program, args) = if is_linked {
        (Protocol::Acp, linked::needed(db, &provider)?, vec!["acp".into()])
    } else {
        (provider.runnable()?.0, provider.installed()?.path.clone(), provider.args.clone())
    };
    prepare(app, &provider, account);
    let mut session = Session {
        program: behind(&program),
        args,
        home: account.isolation_dir.clone(),
        called: provider.name.clone(),
        quirks: provider.quirks.clone(),
        ..session
    };
    if protocol == Protocol::Acp {
        session.known = models::offers(db, account)?;
        session.edition = Some(stamp(&provider, &session));
        session.added = gateway::of(db, &provider)?.map(|gateway| gateway.prefix());
        if db.document::<Vec<String>>(COUNTS_ANEW)?.contains(&provider.id) {
            session.spent = None;
        }
    } else {
        session.spent = None;
    }
    let mut env = if is_linked { linked::env() } else { provider.env(account.isolation_dir.as_deref()) };
    // An agent that is led through another gateway than that of Boite says so itself.
    let led = env.iter().find(|(name, _)| name == "BOITE_SUBSCRIPTION_PROXY_PREFIX").and_then(|(_, own)| own.clone());
    session.added = session.added.or(led);
    if let Some(gateway) = gateway::of(db, &provider)? {
        gateway.lead(app, db, &provider, &mut session, &mut env)?;
    }
    if protocol == Protocol::Pi {
        pi::know(db, &provider, account, &mut session, &env)?;
    }
    let is_second = provider.id == "opencode-v2";
    if let Some(context) = session.context.as_ref().filter(|_| is_second || provider.id == "opencode") {
        opencode::leave_out(is_second, context, &mut env, Path::new(&session.cwd));
    }
    if is_second {
        opencode::lead(&mut session, &mut env, &app.dir.join("opencode-windows.json"));
    }
    Ok((protocol, session, env))
}

/// The program of an agent and the files it has its models from. A person changes them outside Boite too, and a process
/// that waits for its next prompt would answer as if they had not.
fn stamp(provider: &Provider, session: &Session) -> String {
    let program = [&session.program].into_iter().chain(&session.args).map(PathBuf::from);
    let set = provider.env(session.home.as_deref());
    let models = provider.model_sources.iter().filter_map(|source| {
        let Some(variable) = &source.variable else {
            return Some(env::home_dir()?.join(source.path.strip_prefix("~/")?));
        };
        let own = set.iter().rev().find(|(name, _)| name == variable).and_then(|(_, own)| own.clone());
        Some(own.map(PathBuf::from).or_else(|| usual(variable))?.join(&source.path))
    });
    let seen = program.chain(models).filter(|path| path.is_absolute()).map(|path| {
        let is = fs::metadata(&path).ok().map(|about| (host::real(&path).ok(), about.len(), about.modified().ok()));
        format!("{path:?} {is:?}\n")
    });
    seen.collect()
}

/// Remembers that of the agent of a conversation.
pub fn counts_anew(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    let provider = tx.get::<Thread>(thread)?.provider_id;
    let mut known = tx.document::<Vec<String>>(COUNTS_ANEW)?;
    if !known.contains(&provider) {
        known.push(provider);
        tx.put_document(COUNTS_ANEW, &known)?;
    }
    Ok(())
}

/// Where an agent unpacks each time it starts, with these quirks and in this folder of its account: the server of
/// Antigravity writes more than a gigabyte, and leaves it when it is stopped.
pub fn scratch(quirks: &[String], home: Option<&str>) -> Option<String> {
    let home = home.filter(|_| quirks.iter().any(|quirk| quirk == "antigravity"))?;
    // Windows has no room for a long name before those of what is unpacked.
    let name = token::id::<6>("run-");
    Some(Path::new(home).join("tmp").join(name).to_string_lossy().into_owned())
}
