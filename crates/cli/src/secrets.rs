//! `boite secret`: an agent asks for a key on a card and uses it by its reference, without ever seeing it.

use crate::{
    boite::{Boite, Said},
    usage,
};
use anyhow::{Error, Result, bail};
use api::{
    Time,
    secrets::{
        Ask, AskParams, CardStatus, CommandUse, Door, Held, Lifetime, Ran, Revoke, RevokeParams, SecretHeld, SecretRef,
        Use, UseParams, Used, WriteUse,
    },
    threads::AboutParams,
};
use jiff::{Timestamp, Zoned};
use std::{env, ffi::OsString, path::absolute};

pub async fn list(boite: Boite) -> Result<Said> {
    if !boite.args.words.is_empty() {
        usage!("boite secret list takes no arguments");
    }
    let answer = boite.call::<Held>(AboutParams { thread_id: Some(boite.thread()?) }).await?;
    if answer.held.is_empty() {
        return Said::new(["no keys held; ask for one with boite secret ask".into()], &answer);
    }
    Said::new(answer.held.iter().map(line), &answer)
}

fn line(SecretHeld { r#ref, name, lifetime, expires_at, uses, .. }: &SecretHeld) -> String {
    let until = expires_at.map(|end| format!(", until {}", local(end, &Zoned::now())));
    let used = match uses {
        0 => "not used yet".into(),
        1 => "used once".into(),
        times => format!("used {times} times"),
    };
    format!("{ref} {name}: {}{}; {used}", note(*lifetime), until.unwrap_or_default())
}

/// When it is, for who reads it here: the day only if it is another one.
fn local(time: Time, now: &Zoned) -> String {
    let at = Timestamp::from_millisecond(time.0).unwrap_or_default().to_zoned(now.time_zone().clone());
    at.strftime(if at.date() == now.date() { "%H:%M" } else { "%Y-%m-%d %H:%M" }).to_string()
}

fn note(lifetime: Lifetime) -> &'static str {
    match lifetime {
        Lifetime::Once => "one use, within 10 minutes and this turn",
        Lifetime::Turn => "any number of uses until this turn ends",
        Lifetime::Hour => "any number of uses for an hour",
        Lifetime::Conversation => "any number of uses until revoked or this conversation is archived",
    }
}

pub async fn revoke(boite: Boite) -> Result<Said> {
    let (r#ref, thread_id) = (one(&boite, &boite.args.words)?, boite.thread()?);
    let answer = boite.call::<Revoke>(RevokeParams { thread_id, r#ref: r#ref.clone() }).await?;
    let line = if answer.revoked { format!("revoked {ref}") } else { format!("{ref} was already erased") };
    Said::new([line], &answer)
}

pub async fn ask(boite: Boite) -> Result<Said> {
    let [name] = &boite.args.words[..] else { usage!("boite secret ask needs one NAME, e.g. OPENAI_API_KEY") };
    let Some(reason) = boite.args.text("--why") else { usage!("boite secret ask needs --why \"<reason>\"") };
    let minutes = |text: &str| text.parse::<u32>().ok().filter(|minutes| (1..=60).contains(minutes));
    let timeout_minutes =
        boite.args.read_as("--timeout", minutes, |_| "--timeout takes 1 to 60 whole minutes".into())?;
    let asked = AskParams {
        thread_id: boite.thread()?,
        name: name.clone(),
        reason: reason.into(),
        placeholder: boite.args.text("--placeholder").map(Into::into),
        timeout_minutes,
        // The same one, given again, finds the same card or its answer.
        request_id: boite.args.value("--request-id")?,
        replace: false,
    };
    let answer = boite.call::<Ask>(asked).await?;
    let outcome = match (answer.outcome, &answer.r#ref) {
        (CardStatus::Saved, Some(r#ref)) => {
            let note = note(answer.lifetime.unwrap_or_default());
            vec![
                format!("saved {ref}"),
                format!("note: {note}, or until Boite stops; boite secret list shows it again"),
            ]
        }
        (CardStatus::TimedOut, _) => vec!["timed_out".into()],
        (CardStatus::Declined, _) => vec!["declined".into()],
        _ => vec!["cancelled".into()],
    };
    Said::new(outcome, &answer)
}

pub async fn write(boite: Boite) -> Result<Said> {
    let typed = alone(&boite, &boite.args.words)?;
    let (Some(path), Some(key)) = (boite.args.text("--env-file"), boite.args.text("--key")) else {
        usage!("boite secret write needs --env-file <path> and --key <VAR>")
    };
    let r#ref = parsed(typed)?;
    let asked = WriteUse {
        path: absolute(path)?.to_string_lossy().into_owned(),
        key: key.into(),
        allow_unignored: boite.args.has("--allow-unignored"),
    };
    let used = r#use(&boite, r#ref, Door::Write(asked)).await?;
    let line = match &used {
        Used::Write { path, replaced: true } => format!("replaced in {path}"),
        Used::Write { path, .. } => format!("added in {path}"),
        Used::Run(_) | Used::Pipe(_) => bail!("the core ran something"),
    };
    Said::new([line], &used)
}

pub async fn run(boite: Boite) -> Result<Said> {
    let (r#ref, asked) = command(&boite)?;
    let Some(name) = boite.args.own("--as") else { usage!("boite secret run needs --as <VAR>") };
    ran(&r#use(&boite, r#ref, Door::Run(CommandUse { r#as: Some(name), ..asked })).await?)
}

pub async fn pipe(boite: Boite) -> Result<Said> {
    let (r#ref, asked) = command(&boite)?;
    let check_args = boite.args.own("--check").map(|check| vec![check]);
    ran(&r#use(&boite, r#ref, Door::Pipe(CommandUse { check_args, ..asked })).await?)
}

async fn r#use(boite: &Boite, r#ref: SecretRef, door: Door) -> Result<Used> {
    boite.call::<Use>(UseParams { thread_id: boite.thread()?, r#ref, r#use: door }).await
}

fn one(boite: &Boite, words: &[String]) -> Result<SecretRef> {
    parsed(alone(boite, words)?)
}

fn alone<'a>(boite: &Boite, words: &'a [String]) -> Result<&'a str> {
    let [r#ref] = words else { usage!("boite {} needs one ref", boite.called) };
    Ok(r#ref)
}

fn parsed(r#ref: &str) -> Result<SecretRef> {
    r#ref.parse().map_err(|error| Error::msg(format!("ref: {error}")))
}

/// The key, and what was typed after `--`, to run here and with what is set here.
fn command(boite: &Boite) -> Result<(SecretRef, CommandUse)> {
    let (words, called) = (&boite.args.words, &boite.called);
    let Some(before) = boite.args.before_text else { usage!("boite {called} needs -- before the command") };
    let r#ref = one(boite, &words[..before])?;
    let [command, args @ ..] = &words[before..] else { usage!("boite {called} needs a command after --") };
    let text = |(name, value): (OsString, OsString)| Some((name.into_string().ok()?, value.into_string().ok()?));
    let asked = CommandUse {
        command: command.clone(),
        args: args.to_vec(),
        cwd: env::current_dir()?,
        env: Some(env::vars_os().filter_map(text).collect()),
        ..CommandUse::default()
    };
    Ok((r#ref, asked))
}

/// This command says what the other one said, and ends as it did.
fn ran(used: &Used) -> Result<Said> {
    let (Used::Run(ran) | Used::Pipe(ran)) = used else { bail!("the core wrote something") };
    let Ran { exit_code, stdout, stderr, truncated, timed_out } = ran;
    let mut errors = stderr.clone();
    for (is_so, note) in
        [(truncated, "output cut at 1 MB per stream"), (timed_out, "the command was stopped at its deadline")]
    {
        if *is_so {
            errors += &format!("boite secret: {note}\n");
        }
    }
    // As `timeout` does.
    let code = if *timed_out { 124 } else { exit_code.unwrap_or(1) };
    Ok(Said { output: stdout.clone(), errors, code, ..Said::new([], used)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{civil::date, tz};

    #[test]
    fn a_day_is_said_when_it_is_another_one() {
        let zone = tz::offset(1).to_time_zone();
        let at = |day, hour, minute| date(2026, 12, day).at(hour, minute, 26, 0).to_zoned(zone.clone()).unwrap();
        let said = |end: Zoned| local(Time(end.timestamp().as_millisecond()), &at(8, 17, 31));
        assert_eq!((&*said(at(8, 18, 31)), &*said(at(9, 0, 5))), ("18:31", "2026-12-09 00:05"));
    }
}
