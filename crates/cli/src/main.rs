//! `boite`: one program for the core, the host of its agents, and the commands that talk to them.

mod args;
mod ask;
mod boite;
mod browser;
mod builds;
mod commands;
mod core;
mod council;
mod delegate;
mod design;
mod desktop;
mod device;
mod help;
mod logs;
mod mcp;
mod mochi;
mod msys;
mod only;
mod operator;
mod owner;
mod panel_apps;
mod pending;
mod place;
mod plugins;
mod projects;
mod pulls;
mod reach;
mod report;
mod route;
mod rows;
mod secrets;
mod send;
mod server;
mod settings;
mod show;
mod state;
mod talk;
mod thread;
mod threads;
mod todos;
mod transcripts;
mod view;
mod window;
mod workflow;

use anyhow::Result;
use boite_core::{opencode, update};
use std::{env, io, path::Path, process::ExitCode, time::Duration};
use tokio::runtime::Builder;

/// How long a thread that something blocks may go on once the work is done. That is enough for the rest of a file. On
/// Windows such a thread also reads what a program writes, for as long as that runs.
const LEAVES: Duration = Duration::from_secs(3);

const USAGE: &str = "\
Usage: boite <command>, or boite help for those of agents and their owner

  core                runs the core, as this program does when it is called boite-core
    --data-dir <folder> of this data folder, or of BOITE_DATA_DIR
    --port <n>          on this port
    --host <address>    on this address alone; --lan is all of them
    --public-url <url>  behind this HTTPS address
    --import <folder>   with what the Boite of that data folder knows, which it leaves as it is
    --take-identity     and as the machine it was, for its phones and its group: that one must not run any more
    --channel <name>    as stable, or as dev beside the one of every day
    --version           says which one it is, and starts nothing
  core pair           a link that lets a phone or a browser in, once; --owner lets in a computer of yours
  core accounts       who the agents are signed in as; --refresh looks again, --json is for a script
  core group <what>   status, create <name>, invite, join (reads the invitation on its input) or leave
  core tailscale      whether the tailnet reaches this core; on and off, --replace takes the address
  host <folder>       runs the agents of a core, which starts it itself
  echo                an agent that repeats what it is told, for the tests";

fn main() -> ExitCode {
    let mut typed: Vec<_> = env::args_os().map(|word| word.to_string_lossy().into_owned()).collect();
    // The app, the services and the scripts beside it start `boite-core`, and mean the core.
    let is_core = typed.first().is_some_and(|own| Path::new(own).file_stem().is_some_and(|own| own == "boite-core"));
    // The program of before ran a script. An installer of Windows leaves one that is in use, and they name it first for
    // as long as it is there.
    if is_core && typed.get(1).is_some_and(|word| Path::new(word).ends_with("core/main.js")) {
        typed.remove(1);
    }
    // `boite core` beside the app goes through `boite-core cli`, and means the same as anywhere else.
    if is_core && matches!(typed.get(1..3), Some([cli, core]) if cli == "cli" && core == "core") {
        typed.remove(1);
    }
    let args: Vec<_> = typed.iter().skip(1).map(String::as_str).collect();
    let own = args.strip_prefix(&["core"]).or(is_core.then_some(&args[..]));
    // What follows another word of `boite-core`, `cli` or `desktop-run`, is for the program that it names.
    let is_ours = |word: &&str| word.starts_with('-') || matches!(*word, "pair" | "accounts" | "group" | "tailscale");
    let asks = |flags: [&str; 2]| {
        own.is_some_and(|own| own.first().is_some_and(is_ours) && own.iter().any(|word| flags.contains(word)))
    };
    if asks(["--help", "-h"]) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if asks(["--version", "-V"]) || matches!(args[..], ["--version" | "-V"]) {
        println!("{}", *update::VERSION);
        return ExitCode::SUCCESS;
    }
    if let Some(code) = own.and_then(owner::run) {
        return code;
    }
    let done = match args[..] {
        ["core", ref options @ ..] => core::run(options),
        ["change", ref options @ ..] => core::change(options),
        ["try", folder] => update::try_out(Path::new(folder)),
        ["host", folder] => host(Path::new(folder)),
        ["echo"] => {
            agents::echo::run();
            Ok(())
        }
        // What the core starts in the place of OpenCode 2, which it leads through its server.
        ["opencode", ref args @ ..] => match opencode::run(args) {
            Ok(code) => std::process::exit(code),
            Err(error) => Err(error),
        },
        // What the core starts to listen to a dictation.
        ["speech", library, model, voice, threads] => host::speech::run(library, model, voice, threads),
        // What the core starts to have a hidden desktop on Windows, and each program on it.
        ["desktop-hold", name] => host::desktop::hold(name),
        ["desktop-run", name, program, ref args @ ..] => match host::desktop::run(name, program, args) {
            Ok(code) => std::process::exit(code),
            Err(error) => Err(error),
        },
        ["host" | "echo", ..] => Err(anyhow::anyhow!(USAGE)),
        ["cli", ref words @ ..] if is_core => return commands::run(words.iter().map(ToString::to_string).collect()),
        _ if is_core => core::run(&args),
        _ => return commands::run(typed.into_iter().skip(1).collect()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("boite-core: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn host(folder: &Path) -> Result<()> {
    host::begin();
    until_done(&mut Builder::new_current_thread(), host::server::run(folder))?
}

/// Does all the work of a program that ends with it, whatever still blocks a thread then.
fn until_done<T>(threads: &mut Builder, work: impl Future<Output = T>) -> io::Result<T> {
    let runtime = threads.enable_all().build()?;
    let done = runtime.block_on(work);
    runtime.shutdown_timeout(LEAVES);
    // Those it cut then.
    host::settle();
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread::sleep, time::Instant};

    #[test]
    fn a_thread_that_something_blocks_holds_no_program_back() {
        let began = Instant::now();
        let work = async {
            host::task::spawn_blocking(|| sleep(Duration::from_secs(60)));
            "done"
        };
        assert_eq!(until_done(&mut Builder::new_current_thread(), work).unwrap(), "done");
        assert!(began.elapsed() < Duration::from_secs(30));
    }
}
