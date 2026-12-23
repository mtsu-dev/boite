//! `boite`: one program for the core, the host of its agents, and the commands that talk to them.

mod args;
mod ask;
mod boite;
mod browser;
mod commands;
mod contacts;
mod core;
mod council;
mod delegate;
mod design;
mod desktop;
mod logs;
mod mochi;
mod panel_apps;
mod place;
mod plugins;
mod projects;
mod pulls;
mod report;
mod resident;
mod secrets;
mod settings;
mod show;
mod state;
mod talk;
mod threads;
mod todos;
mod transcripts;
mod view;
mod window;
mod workflow;

use anyhow::Result;
use boite_core::update;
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
  host <folder>       runs the agents of a core, which starts it itself
  echo                an agent that repeats what it is told, for the tests";

fn main() -> ExitCode {
    let typed: Vec<_> = env::args().collect();
    let args: Vec<_> = typed.iter().skip(1).map(String::as_str).collect();
    // The app, the services and the scripts beside it start `boite-core`, and mean the core.
    let is_core = typed.first().is_some_and(|own| Path::new(own).file_stem().is_some_and(|own| own == "boite-core"));
    let done = match args[..] {
        ["core", ref options @ ..] => core::run(options),
        ["change", ref options @ ..] => core::change(options),
        ["try", folder] => update::try_out(Path::new(folder)),
        ["host", folder] => host(Path::new(folder)),
        ["echo"] => {
            agents::echo::run();
            Ok(())
        }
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
    until_done(&mut Builder::new_current_thread(), host::server::run(folder))?
}

/// Does all the work of a program that ends with it, whatever still blocks a thread then.
fn until_done<T>(threads: &mut Builder, work: impl Future<Output = T>) -> io::Result<T> {
    let runtime = threads.enable_all().build()?;
    let done = runtime.block_on(work);
    runtime.shutdown_timeout(LEAVES);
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
            tokio::task::spawn_blocking(|| sleep(Duration::from_secs(60)));
            "done"
        };
        assert_eq!(until_done(&mut Builder::new_current_thread(), work).unwrap(), "done");
        assert!(began.elapsed() < Duration::from_secs(30));
    }
}
