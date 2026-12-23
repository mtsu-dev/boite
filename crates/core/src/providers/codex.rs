//! What Codex starts with, besides what each agent does.

use super::Provider;
use crate::{
    error::Result,
    gateway,
    settings::{compaction, settings},
    store::Db,
};
use agents::{Compaction, Env, Session};
use api::threads::{PermissionMode, Thread};

/// How much of what the person allows is there when a summary beside the work begins, as with the agents that Boite
/// sums up itself.
const START: f64 = 0.8;

pub fn complete(db: &Db, provider: &Provider, thread: &Thread, session: &mut Session, env: &mut Env) -> Result<()> {
    let settings = settings(db)?;
    let rules = compaction(&settings, thread);
    let tokens = rules.auto_compact.and_then(|rule| rule.tokens).map(|tokens| u64::from(tokens.0));
    let window = thread.context.as_ref().and_then(|context| context.window);
    // A provider that is not OpenAI's may not know how, and neither may a gateway.
    let sums_up = !names_provider(&session.args) && gateway::of(db, provider)?.is_none();
    let starts_at = tokens.zip(window).filter(|_| rules.background_compaction && sums_up).map(share);
    session.compaction = Some(Compaction { tokens, background: rules.background_compaction, starts_at, summary: None });
    session.measured = thread.context.clone();
    // Nobody types in the others.
    let is_alone =
        thread.parent_thread_id.is_some() || thread.agent_session_id.is_some() || thread.council_id.is_some();
    session.predicts = settings.prompt_suggestions && !is_alone;
    if cfg!(windows) && session.permission_mode == PermissionMode::Plan {
        let is_path = |name: &str| name.eq_ignore_ascii_case("PATH");
        let own = env.iter().rev().find(|(name, _)| is_path(name)).and_then(|(_, value)| value.clone());
        let path = own.or_else(|| std::env::var("PATH").ok()).unwrap_or_default();
        env.extend(
            without_store(&path, |file| std::path::Path::new(file).is_file()).map(|path| ("PATH".into(), Some(path))),
        );
    }
    Ok(())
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

/// The first PowerShell on the `PATH` is the one that Codex runs commands in, and that of the Microsoft Store does not
/// start in the sandbox of a session that only reads. Without the folders of the Store, it takes the one of Windows.
fn without_store(path: &str, is_there: impl Fn(&str) -> bool) -> Option<String> {
    let in_store = |folder: &str| folder.split(['/', '\\']).any(|part| part.eq_ignore_ascii_case("WindowsApps"));
    let folders = || path.split(';').filter(|folder| !folder.is_empty());
    let first = folders().find(|folder| is_there(&format!("{folder}\\pwsh.exe")))?;
    in_store(first).then(|| folders().filter(|folder| !in_store(folder)).collect::<Vec<_>>().join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_s_powershell_is_left_out_when_it_comes_first() {
        let store = r"C:\Users\ada\AppData\Local\Microsoft\WindowsApps";
        let path = format!(r"C:\Windows;{store};C:\pwsh");
        let has =
            |found: &'static [&str]| move |file: &str| found.iter().any(|folder| file == format!(r"{folder}\pwsh.exe"));
        let store_first = without_store(&path, |file| file.contains("WindowsApps") || file.starts_with(r"C:\pwsh"));
        assert_eq!(store_first.as_deref(), Some(r"C:\Windows;C:\pwsh"));
        assert_eq!(without_store(&path, has(&[r"C:\Windows"])), None);
        assert_eq!(without_store(&path, has(&[])), None);
    }

    #[test]
    fn a_summary_begins_at_a_share_of_the_window() {
        assert_eq!([(100_000, 200_000), (1, 1_000_000), (900_000, 200_000)].map(share), [40, 1, 100]);
    }

    #[test]
    fn a_provider_of_the_person_s_own_is_seen() {
        let args = |arg: &str| names_provider(&["-c".into(), arg.into()]);
        assert!(args("model_provider=\"azure\"") && args("--config=model_provider = x"));
        assert!(!args("model_providers.azure.name=x") && !args("my_model_provider=x"));
    }
}
