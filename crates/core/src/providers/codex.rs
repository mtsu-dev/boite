//! What Codex starts with, besides what each agent does.

use super::{Provider, newest::is_newer};
use crate::{
    error::Result,
    gateway,
    settings::{compaction, limit, settings},
    store::Db,
};
use agents::{Compaction, Env, Session};
use api::{
    settings::CompactionPolicy,
    threads::{PermissionMode, Thread},
};
use std::env::var_os;

/// How much of what the person allows is there when a summary beside the work begins, as with the agents that Boite
/// sums up itself.
const START: f64 = 0.8;

pub fn complete(db: &Db, provider: &Provider, thread: &Thread, session: &mut Session, env: &mut Env) -> Result<()> {
    let settings = settings(db)?;
    let rules = compaction(&settings, thread);
    let (tokens, background) = (limit(&rules), rules.background_compaction);
    let starts_at = starts_at(db, provider, thread, &rules)?;
    session.compaction = Some(Compaction { tokens, background, starts_at, summary: None });
    session.measured = thread.context.clone();
    // Nobody types in the others.
    let is_alone =
        thread.parent_thread_id.is_some() || thread.agent_session_id.is_some() || thread.council_id.is_some();
    session.suggests = settings.prompt_suggestions && !is_alone;
    if session.permission_mode == PermissionMode::Plan {
        let is_path = |name: &str| name.eq_ignore_ascii_case("PATH");
        let own = env.iter().rev().find(|(name, _)| is_path(name)).and_then(|(_, value)| value.clone().map(Into::into));
        let path = own.or_else(|| var_os("PATH")).unwrap_or_default();
        env.extend(host::sandbox_path(&path).map(|path| ("PATH".into(), Some(path))));
    }
    Ok(())
}

/// Where Codex begins a summary beside the work by itself, if it does.
pub fn starts_at(db: &Db, provider: &Provider, thread: &Thread, rules: &CompactionPolicy) -> Result<Option<u8>> {
    let window = thread.context.as_ref().and_then(|context| context.window);
    // A provider that is not OpenAI's may not know how, and neither may a gateway or an older Codex.
    let is_able = provider.version().is_none_or(sums_up);
    let sums_up = is_able && !names_provider(&provider.args) && gateway::of(db, provider)?.is_none();
    Ok(limit(rules).zip(window).filter(|_| rules.background_compaction && sums_up).map(share))
}

/// Whether this version makes a summary beside the work.
fn sums_up(version: &str) -> bool {
    is_newer("0.162.999", version)
}

/// Codex counts in percent of the window, not of what the person allows.
fn share((tokens, window): (u64, u64)) -> u8 {
    (START * tokens as f64 / window.max(1) as f64 * 100.0).round().clamp(1.0, 100.0) as u8
}

/// Whether the person's arguments have it work with another provider.
fn names_provider(args: &[String]) -> bool {
    args.iter().any(|arg| {
        let mut before = arg.match_indices("model_provider").map(|(at, name)| (&arg[..at], &arg[at + name.len()..]));
        before.any(|(before, after)| {
            after.trim_start().starts_with('=') && before.chars().next_back().is_none_or(|last| " =\"\t".contains(last))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_begins_at_a_share_of_the_window() {
        assert_eq!([(100_000, 200_000), (1, 1_000_000), (900_000, 200_000)].map(share), [40, 1, 100]);
    }

    #[test]
    fn an_older_codex_leaves_the_summary_to_the_copies_of_boite() {
        let versions = ["0.144.6", "0.162.1", "0.163.0-alpha.2", "0.163.0", "0.179.0", "1.0.0"];
        assert_eq!(versions.map(sums_up), [false, false, true, true, true, true]);
    }

    #[test]
    fn a_provider_of_the_person_s_own_is_seen() {
        let args = |arg: &str| names_provider(&["-c".into(), arg.into()]);
        assert!(args("model_provider=\"azure\"") && args("--config=model_provider = x"));
        assert!(!args("model_providers.azure.name=x") && !args("my_model_provider=x"));
    }
}
