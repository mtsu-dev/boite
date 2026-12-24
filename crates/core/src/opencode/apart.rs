//! The database that a child of a conversation has for itself.
//!
//! Each OpenCode 2 is the only one that writes to its database, so children that work at the same time wait for each
//! other there. The credentials of the gateway are in the variables of the agent and not in the database of the
//! account, so a child that works through it can start with one of its own.

use crate::{
    App,
    error::{Result, log},
    store::Db,
    team,
};
use agents::{Env, Session};
use api::{ThreadId, accounts::Account, threads::Thread};
use std::{env, fs, path::Path};

const SECOND: &str = "opencode-v2";
/// OpenCode looks for this name in its own folder of data.
const VARIABLE: &str = "OPENCODE_DB";

fn named(thread: ThreadId) -> String {
    format!("boite-{thread}.db")
}

fn told<'a>(env: &'a Env, name: &str) -> Option<&'a str> {
    env.iter().rev().find(|(known, _)| known == name)?.1.as_deref()
}

/// Gives it to one that works through the gateway. A session that began in the database of the account goes on there.
pub fn set_apart(db: &Db, thread: &Thread, session: &Session, env: &mut Env) -> Result<()> {
    let is_led =
        session.added.as_deref().zip(session.model.as_deref()).is_some_and(|(led, model)| model.starts_with(led));
    let Some(home) = told(env, "XDG_DATA_HOME").filter(|_| is_led) else { return Ok(()) };
    if told(env, VARIABLE).is_some() || env::var_os(VARIABLE).is_some() || !team::is_child(db, thread)? {
        return Ok(());
    }
    let name = named(thread.id);
    if session.resume.is_none() || Path::new(home).join("opencode").join(&name).exists() {
        env.push((VARIABLE.into(), Some(name)));
    }
    Ok(())
}

/// These conversations are gone for good, and so are their databases.
pub fn forget(app: &'static App, threads: &[ThreadId]) -> Result<()> {
    let Ok(provider) = app.providers.get(SECOND) else { return Ok(()) };
    let accounts = app.read(|view| view.rows::<Account>("WHERE provider = ?1", [SECOND]))?;
    for account in accounts {
        let env = provider.env(account.isolation_dir.as_deref());
        let Some(home) = told(&env, "XDG_DATA_HOME") else { continue };
        let folder = Path::new(home).join("opencode");
        for thread in threads {
            for end in ["", "-wal", "-shm", "-journal"] {
                let file = folder.join(named(*thread) + end);
                // A link would lead to what is not ours.
                if fs::symlink_metadata(&file).is_ok_and(|about| about.is_file())
                    && let Err(error) = fs::remove_file(&file)
                {
                    log!("acp: {} stays: {error}", file.display());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads;
    use api::{AccountId, Time, accounts::AccountStatus};
    use std::process;

    #[test]
    fn only_a_child_that_works_through_the_gateway_is_set_apart() {
        let account = Account {
            id: AccountId::new(),
            provider_id: SECOND.into(),
            label: SECOND.into(),
            isolation_dir: None,
            status: AccountStatus::Ok,
            identity: None,
            created_at: Time(0),
            login_revision: None,
        };
        let above = threads::blank(Time(0), &account, "/".into());
        let child = Thread { parent_thread_id: Some(above.id), ..threads::blank(Time(0), &account, "/".into()) };
        let home = env::temp_dir().join(format!("boite-apart-{}", process::id()));
        let known = (String::from("XDG_DATA_HOME"), Some(home.to_string_lossy().into_owned()));
        let session = |model: &str, resume: Option<&str>| Session {
            model: Some(model.into()),
            added: Some("gateway/".into()),
            resume: resume.map(String::from),
            ..Session::default()
        };
        let has = |thread: &Thread, session: &Session, own: Option<&str>| {
            let mut env: Env = vec![known.clone()];
            env.extend(own.map(|own| (VARIABLE.into(), Some(own.into()))));
            set_apart(&Db::empty(), thread, session, &mut env).unwrap();
            told(&env, VARIABLE).map(String::from)
        };
        let new = session("gateway/model", None);
        let name = format!("boite-{}.db", child.id);
        assert_eq!(has(&child, &new, None).as_ref(), Some(&name));
        assert_eq!(has(&child, &new, Some("custom.db")).as_deref(), Some("custom.db"));
        assert_eq!(has(&above, &new, None), None);
        assert_eq!(has(&child, &session("other/model", None), None), None);
        assert_eq!(has(&child, &Session { added: None, ..new }, None), None);

        // One from before it had its own goes on where it was.
        let again = session("gateway/model", Some("ses_1"));
        assert_eq!(has(&child, &again, None), None);
        fs::create_dir_all(home.join("opencode")).unwrap();
        fs::write(home.join("opencode").join(&name), "").unwrap();
        assert_eq!(has(&child, &again, None), Some(name));
        fs::remove_dir_all(home).unwrap();
    }
}
