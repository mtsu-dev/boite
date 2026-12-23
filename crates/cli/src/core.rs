//! The core, as those who start it ask for it: the desktop app, a service, a container or a person.

use anyhow::{Context, Result, bail};
use boite_core::{
    import::{Import, Mode},
    server::{self, Ending, Start},
    update,
};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    thread::available_parallelism,
};
use tokio::runtime::Builder;

/// Where it keeps what it knows, and how it starts.
fn read<'a>(typed: &[&'a str]) -> Result<(PathBuf, Start<'a>)> {
    let public_url = env::var("BOITE_PUBLIC_URL").ok();
    let mut start = Start { channel: "stable".into(), public_url, ..Start::default() };
    let mut folder = None;
    let mut options = typed.iter().copied().peekable();
    while let Some(option) = options.next() {
        let mut value = || options.next_if(|value| !value.starts_with("--"));
        match option {
            "--port" => {
                let port = value();
                let wrong = || {
                    let given = port.unwrap_or("(nothing)");
                    format!("--port expects an integer between 0 and 65535, got {given}")
                };
                start.port = Some(port.and_then(|port| port.parse().ok()).with_context(wrong)?);
            }
            "--host" => start.host = value().map(Into::into),
            "--lan" => start.host = Some("0.0.0.0".into()),
            "--public-url" => {
                start.public_url = Some(value().context("--public-url expects an HTTPS origin")?.into());
            }
            "--data-dir" => folder = Some(Path::new(value().context("--data-dir expects a path")?)),
            "--channel" => match value() {
                Some(channel @ ("stable" | "dev")) => start.channel = channel.into(),
                other => bail!("--channel expects stable or dev, got {}", other.unwrap_or("(nothing)")),
            },
            "--import" => {
                let folder = Path::new(value().context("--import expects a data folder")?);
                start.import = Some(Import { folder, mode: Mode::Trial });
            }
            "--take-identity" => {
                start.import.as_mut().context("--take-identity goes after --import <folder>")?.mode = Mode::Machine;
            }
            // A service outlives the release that its command was written for.
            unknown if unknown.starts_with('-') => eprintln!("boite-core: {unknown} means nothing to this Boite"),
            unknown => bail!("there is no command {unknown}"),
        }
    }
    Ok((client::folder::data(folder, start.channel == "dev")?, start))
}

/// The data folder of the core that has these options.
pub fn folder(typed: &[&str]) -> Result<PathBuf> {
    read(typed).map(|(folder, _)| folder)
}

pub fn run(typed: &[&str]) -> Result<()> {
    let (folder, start) = read(typed)?;
    update::begin(&folder, typed)?;
    host::share_memory();
    let threads = available_parallelism().map_or(2, usize::from).min(4);
    let runtime = Builder::new_multi_thread().worker_threads(threads).enable_all().build()?;
    let program = env::current_exe()?;
    match runtime
        .block_on(server::run(&folder, &program, start))
        .map_err(|error| update::give_up(&folder, typed, error))?
    {
        Ending::All | Ending::Core => Ok(()),
        Ending::Update => Err(host::turn_into(Command::new(program).arg("change").args(typed)).into()),
    }
}

/// What a core becomes for the next one to take its place, which gets the same options.
pub fn change(typed: &[&str]) -> Result<()> {
    let (folder, _) = read(typed)?;
    Builder::new_current_thread().enable_all().build()?.block_on(update::change(&folder, typed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_read_as_it_always_was() {
        let (folder, start) =
            read(&["--what", "--port", "0", "--lan", "--data-dir", "/tmp/here", "--channel", "dev"]).unwrap();
        assert_eq!((folder.as_path(), start.port), (Path::new("/tmp/here"), Some(0)));
        assert_eq!((start.host.as_deref(), start.channel.as_str()), (Some("0.0.0.0"), "dev"));
        for (typed, said) in [
            (&["--port", "70000"][..], "--port expects an integer between 0 and 65535, got 70000"),
            (&["--port"], "--port expects an integer between 0 and 65535, got (nothing)"),
            (&["--channel", "beta"], "--channel expects stable or dev, got beta"),
            (&["--data-dir", "--lan"], "--data-dir expects a path"),
            (&["--public-url"], "--public-url expects an HTTPS origin"),
        ] {
            assert_eq!(read(typed).err().unwrap().to_string(), said);
        }
    }
}
