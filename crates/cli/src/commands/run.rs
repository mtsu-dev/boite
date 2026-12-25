//! Runs what is typed: its output, its errors and its code are those a shell expects.

use super::{Run, find, is_plugins};
use crate::{
    args::{Args, Usage, wrong},
    boite::{Boite, Said},
    builds, desktop, help, msys, only, plugins,
    reach::{Reach, reach},
};
use anyhow::{Error, Result, anyhow};
use boite_core::{COMMAND_NAMED, is_command_name};
use serde_json::json;
use std::{
    io::{self, Write},
    process::ExitCode,
};

pub fn run(typed: Vec<String>) -> ExitCode {
    // The fleet runs this one: it speaks bytes, and ends with codes of its own.
    if let [family, action, words @ ..] = &typed[..]
        && family == "builds"
        && action == "link"
        && !words.iter().any(|word| word == "--help")
    {
        return builds::link(words);
    }
    let (args, read) = Args::read(msys::undone(typed));
    let (words, is_json) = (args.words.clone(), args.has("--json"));
    let read =
        read.map_err(|error| if words.first().is_some_and(|word| word == "design") { plain(error) } else { error });
    let (output, errors, code) = match read.and_then(|()| answer(args).map_err(|error| of_its_family(error, &words))) {
        Ok(Said { value, errors, code, .. }) if is_json => (format!("{value}\n"), errors, code),
        Ok(Said { output, errors, code, .. }) => (output, errors, code),
        Err(error) => match error.downcast_ref::<Usage>() {
            Some(usage) => (String::new(), told(usage, &words), 2),
            None => (String::new(), format!("error: {error:#}\n"), 1),
        },
    };
    // Whoever reads may have had enough, as `head` does.
    let _ = io::stdout().write_all(output.as_bytes());
    let _ = io::stderr().write_all(errors.as_bytes());
    // Some systems keep only the last byte of it: none of those of a failure may look like a success.
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// These two read their words themselves: one that is wrong is an ordinary error, without how the command is written.
fn of_its_family(error: Error, words: &[String]) -> Error {
    let is_theirs = match words {
        [family, ..] if family == "design" => true,
        [family, action, ..] => family == "mochi" && action != "event",
        _ => false,
    };
    if is_theirs { plain(error) } else { error }
}

fn plain(error: Error) -> Error {
    if error.is::<Usage>() { anyhow!("{error}") } else { error }
}

fn told(Usage { message, is_whole }: &Usage, words: &[String]) -> String {
    let message = message.lines().next().map(|line| format!("{line}\n")).unwrap_or_default();
    if *is_whole || message.starts_with("usage: ") { message } else { message + &help::hint(words) }
}

fn answer(mut args: Args) -> Result<Said> {
    if let Some(words) = args.help() {
        let text = match &words[..] {
            [family] if family == "desktop" => help_of_desktops(&args)?,
            words => help::about(words)?,
        };
        let said = Said::new([text.clone()], &json!({ "help": text }))?;
        // All of it is no answer to anything: a script that forgot its command must not take it for one.
        let is_all = words.is_empty() && !args.has("--json");
        return Ok(if is_all { Said { errors: said.output, output: String::new(), ..said } } else { said });
    }
    if args.words.is_empty() {
        return Err(wrong(""));
    }
    let (run, length): (Run, _) = match is_plugins(&args.words[0]) {
        // No plugin has such a command, and nobody needs a core to know it.
        true if !is_command_name(&args.words[0]) => return Err(help::unknown(&args.words[0], COMMAND_NAMED)),
        true => (|boite| Box::pin(plugins::run(boite)), 1),
        false => find(args.naming()).map(|(command, length)| (command.run, length))?,
    };
    let called = args.take_words(length);
    only::check(&args, &called)?;
    runtime()?.block_on(async {
        let Reach { client, principal, is_agent, thread } =
            reach(&args, &called).await.map_err(|error| help::guessed(&called).unwrap_or(error))?;
        let agent = thread.filter(|_| is_agent);
        let open = client.clone();
        let said = run(Boite { args, client, called, principal, agent, thread }).await;
        open.close().await;
        said
    })
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()
}

/// Only the core knows what drives the programs of a conversation. Without one, it is what usually does.
fn help_of_desktops(args: &Args) -> Result<String> {
    let text = runtime()?.block_on(async {
        let Ok(reached) = reach(args, "desktop").await else { return desktop::HELP };
        let text = desktop::help(&reached).await;
        reached.client.close().await;
        text
    });
    Ok(text.trim_end().into())
}
