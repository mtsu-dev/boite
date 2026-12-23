//! `boite`: one program for the core, the host of its agents, and the commands that talk to them.

mod args;
mod ask;
mod boite;
mod browser;
mod commands;
mod council;
mod delegate;
mod design;
mod desktop;
mod install;
mod logs;
mod mochi;
mod place;
mod projects;
mod pulls;
mod report;
mod resident;
mod secrets;
mod settings;
mod show;
mod talk;
mod threads;
mod todos;
mod view;
mod window;
mod workflow;

use anyhow::{Context, Result, bail};
use boite_core::{
    import::Import,
    server::{self, Ending, Start},
    update,
};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread::available_parallelism,
};
use tokio::runtime::Builder;

const USAGE: &str = "\
Usage: boite <command>, or boite help for those of agents and their owner

  core                runs the core of the data folder (BOITE_DATA_DIR)
    --port <n>          on this port
    --import <folder>   with what the Boite of that data folder knows, which it leaves as it is
    --take-identity     and as the machine it was, for its phones and its group: that one must not run any more
    --channel <name>    as stable, or as dev beside the one of every day
  install             puts this release where Boite then updates itself
    --into <folder>     there
    --port <n>          for the service that is written, on Linux
  host <folder>       runs the agents of a core, which starts it itself
  echo                an agent that repeats what it is told, for the tests";

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["core", ref options @ ..] => core(options),
        ["change", ref options @ ..] => change(options),
        ["install", ref options @ ..] => install::run(options),
        ["facts"] => {
            println!("{}", update::facts());
            Ok(())
        }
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
        _ => return commands::run(args.iter().map(ToString::to_string).collect()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn core(args: &[&str]) -> Result<()> {
    let mut start = Start { channel: "stable".into(), ..Start::default() };
    let mut options = args.iter();
    while let Some(option) = options.next() {
        match *option {
            "--port" => {
                let port = options.next().and_then(|port| port.parse().ok());
                start.port = Some(port.context("--port needs a number")?);
            }
            "--import" => {
                let folder = Path::new(options.next().context("--import needs a data folder")?);
                start.import = Some(Import { folder, identity: false });
            }
            "--channel" => {
                let known = options.next().filter(|channel| ["stable", "dev"].contains(channel));
                start.channel = known.context("--channel is stable or dev")?.to_string();
            }
            "--take-identity" => {
                start.import.as_mut().context("--take-identity goes after --import <folder>")?.identity = true;
            }
            unknown => bail!("unknown option {unknown}\n\n{USAGE}"),
        }
    }
    host::share_memory();
    let threads = available_parallelism().map_or(2, usize::from).min(4);
    let runtime = Builder::new_multi_thread().worker_threads(threads).enable_all().build()?;
    let program = env::current_exe()?;
    match runtime.block_on(server::run(&data_dir()?, &program, start))? {
        Ending::All | Ending::Core => Ok(()),
        Ending::Update => Err(host::turn_into(Command::new(program).arg("change").args(args)).into()),
    }
}

/// What a core becomes to bring the next one, which gets the same options.
fn change(options: &[&str]) -> Result<()> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(update::change(&data_dir()?, &env::current_exe()?, options))
}

fn host(folder: &Path) -> Result<()> {
    Builder::new_current_thread().enable_all().build()?.block_on(host::server::run(folder))
}

/// Not the folder of the current Boite: this core writes another journal.
fn data_dir() -> Result<PathBuf> {
    if let Some(folder) = env::var_os("BOITE_DATA_DIR") {
        return Ok(folder.into());
    }
    let home = env::home_dir().context("this user has no home folder: set BOITE_DATA_DIR")?;
    Ok(match env::consts::OS {
        "windows" => {
            env::var_os("LOCALAPPDATA").map_or_else(|| home.join("AppData/Local"), PathBuf::from).join("Boite3")
        }
        "macos" => home.join("Library/Application Support/Boite3"),
        _ => env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from).join("boite3"),
    })
}
