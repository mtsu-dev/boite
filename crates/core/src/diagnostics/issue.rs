//! An issue for the developers, with what an export says of the machine and as much of the log as there is room for. The
//! person sends it, or their own `gh` does.

use super::{export, reach, summary::AVAILABLE};
use crate::{
    Caller,
    error::{Error, Result, log},
    router::Ctx,
    veil::{Veil, clean},
    words,
};
use api::logs::{Drafted, Environment, ExportParams, Exported, IssueParams, Login};
use std::{process, time::Duration};
use tokio::process::Command;

const REPOSITORY: &str = "mtsu-dev/boite";
/// What GitHub takes in an issue, and the most of it that goes in an address.
const BODY: usize = 60_000;
const SHORT: usize = 2000;
/// How long the address of a new issue may be. Whoever is not signed in is sent to a page whose own address holds this
/// one, and GitHub answers a longer one with an error, never with the form.
const ADDRESS: usize = 3000;

pub async fn issue(ctx: Ctx, asked: IssueParams) -> Result<Drafted> {
    let (title, description) = (asked.title.trim(), asked.description.trim());
    if !(4..=200).contains(&title.chars().count()) || title.contains(char::is_control) {
        return Err(Error::Invalid("title: expected 4 to 200 characters on one line".into()));
    }
    if !(1..=20_000).contains(&description.chars().count()) {
        return Err(Error::Invalid("description: expected 1 to 20000 characters".into()));
    }
    let veil = ctx.app.read(|view| {
        reach(view, ctx.caller, asked.thread_id)?;
        Veil::new(ctx.app, view)
    })?;
    let (title, description) = (veil.text(&clean(title, 200)), veil.text(&clean(description, 20_000)));
    let logs = ExportParams { thread_id: asked.thread_id, ..ExportParams::default() };
    let logs = if asked.include_logs == Some(false) { None } else { Some(export(ctx, logs).await?) };
    let body = body(&description, logs.as_ref(), BODY);
    let gh = login().await;
    let (mut url, mut error) = (None, None);
    if asked.submit == Some(true) {
        match (ctx.caller, gh) {
            // An agent that was led astray must not speak in public as its owner.
            (Caller::Agent(_), _) => {
                error = Some("An agent cannot publish an issue. Its owner opens the link and sends it.".into());
            }
            (_, Login::Ready) => match create(&title, &body).await {
                Ok(made) => url = Some(made),
                Err(why) => error = Some(clean(&format!("{why:#}"), 500)),
            },
            (_, Login::Missing) => error = Some("The GitHub CLI is not installed on this machine.".into()),
            (_, Login::Unauthenticated) => error = Some("Run `gh auth login` on this machine first.".into()),
        }
    }
    Ok(Drafted {
        repository: REPOSITORY.into(),
        prefill_url: address(&title, &description, logs.as_ref()),
        title,
        body,
        url,
        gh,
        error,
        export_path: logs.and_then(|logs| logs.path),
    })
}

/// What an issue says: the words of the person, then the machine, the problems, and as many lines as there is room for.
fn body(description: &str, logs: Option<&Exported>, most: usize) -> String {
    let mut body = format!("### What happened\n\n{description}\n");
    if let Some(Exported { text, summary, .. }) = logs {
        let Environment { version, channel, platform, os_release, arch, .. } = &summary.environment;
        body += &format!("\n### Machine\n\nBoite {version} ({channel}) on {platform} {os_release} {arch}\n");
        let agents = summary.environment.providers.iter().filter(|agent| agent.state == AVAILABLE);
        let agents: Vec<_> = agents.map(|it| format!("{} {}", it.id, it.version.as_deref().unwrap_or("-"))).collect();
        body += &format!("Agents: {}\n", if agents.is_empty() { "none".into() } else { agents.join(", ") });
        if !summary.problems.is_empty() {
            body += "\n### Problems\n\n";
        }
        for trouble in summary.problems.iter().take(15) {
            body += &format!("- {trouble}\n");
        }
        let log = text.rsplit("\n## Timeline").next().unwrap_or_default();
        let mut room = most.saturating_sub(body.len() + 40);
        let fits = |line: &&str| {
            let fits = line.len() < room;
            room = room.saturating_sub(line.len() + 1);
            fits
        };
        let mut lines: Vec<_> = log.lines().skip(1).collect::<Vec<_>>().into_iter().rev().take_while(fits).collect();
        lines.reverse();
        if !lines.is_empty() {
            body += &format!("\n### Log\n\n```text\n{}\n```\n", lines.join("\n").replace("```", "'''"));
        }
    }
    words::start(&body, most)
}

/// Where a new issue is written, with as much in it as an address can hold. A letter may take nine there.
fn address(title: &str, description: &str, logs: Option<&Exported>) -> String {
    let start = format!("https://github.com/{REPOSITORY}/issues/new?title={}&body=", words::escaped(title));
    let lengths = std::iter::successors(Some(SHORT), |most| Some(most * 3 / 4).filter(|most| *most > 0));
    let mut bodies = lengths.map(|most| words::escaped(&body(description, logs, most)));
    let fits = bodies.find(|body| start.len() + body.len() <= ADDRESS).unwrap_or_default();
    start + &fits
}

async fn gh(args: &[&str], input: &str, limit: u64) -> anyhow::Result<process::Output> {
    let program = host::locate("gh").ok_or_else(|| anyhow::anyhow!("gh is not installed"))?;
    let mut command = Command::new(program);
    command.args(args).env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    host::run(command, input.as_bytes(), Duration::from_secs(limit)).await
}

async fn login() -> Login {
    if host::locate("gh").is_none() {
        return Login::Missing;
    }
    let status = gh(&["auth", "status", "--hostname", "github.com"], "", 10).await;
    if status.is_ok_and(|said| said.status.success()) { Login::Ready } else { Login::Unauthenticated }
}

/// Where the issue is.
async fn create(title: &str, body: &str) -> anyhow::Result<String> {
    let args = ["issue", "create", "--repo", REPOSITORY, "--title", title, "--body-file", "-"];
    let said = gh(&args, body, 30).await?;
    let url = String::from_utf8_lossy(&said.stdout).trim().to_string();
    anyhow::ensure!(said.status.success() && url.starts_with("https://"), "{}", String::from_utf8_lossy(&said.stderr));
    log!(Info, "an issue was made: {url}");
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_never_longer_than_github_takes() {
        let said = "The list stays empty. ".repeat(200);
        let short = address("The list stays empty", &said, None);
        assert!(short.len() <= ADDRESS && short.len() > ADDRESS / 2, "{}", short.len());
        let wide = address(&"\u{7a7a}".repeat(200), &"\u{7a7a}".repeat(2000), None);
        assert!(wide.len() <= ADDRESS && !wide.ends_with("&body="), "{}", wide.len());
    }
}
