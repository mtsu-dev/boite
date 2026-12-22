//! `boite install`: puts the release it is run from where Boite can later replace it by itself.

use anyhow::{Context, Result, bail};
use boite_core::update::Place;
use std::{env, fs, path::PathBuf};

pub fn run(options: &[&str]) -> Result<()> {
    let (mut root, mut port) = (None, "7347");
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let value = options.next().with_context(|| format!("{option} needs a value"))?;
        match *option {
            "--into" => root = Some(PathBuf::from(value)),
            "--port" if value.parse::<u16>().is_ok() => port = value,
            _ => bail!("install takes --into <folder> and --port <number>, not {option} {value}"),
        }
    }
    let root = std::path::absolute(root.map_or_else(usual, Ok)?)?;
    let place = Place::install(&root, &env::current_exe()?.canonicalize()?)?;
    println!("Boite {} is in {}.", place.version, root.display());
    if env::consts::OS == "linux" { service(&place, port) } else { Ok(()) }
}

fn usual() -> Result<PathBuf> {
    let home = env::home_dir().context("this user has no home folder: say --into <folder>")?;
    Ok(home.join(if env::consts::OS == "windows" { "AppData/Local/Programs/Boite3" } else { ".local/lib/boite3" }))
}

/// Writes how systemd keeps Boite running. Whether it does is for the person to say.
fn service(place: &Place, port: &str) -> Result<()> {
    let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.or_else(|| Some(env::home_dir()?.join(".config"))).context("this user has no home folder")?;
    let unit = config.join("systemd/user/boite3.service");
    let program = place.program().to_string_lossy().replace('%', "%%");
    let text = format!(
        "[Unit]\n\
         Description=Boite\n\
         After=network-online.target\n\
         \n\
         [Service]\n\
         ExecStart=\"{program}\" core --port {port}\n\
         Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin:/bin\n\
         Restart=always\n\
         RestartSec=5\n\
         # The agents belong to another process, which goes on while the core restarts.\n\
         KillMode=process\n\
         # When the system ends one of them for want of memory, the others and the core go on.\n\
         OOMPolicy=continue\n\
         # An update names the process that takes over.\n\
         NotifyAccess=main\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    );
    if !unit.exists() {
        fs::create_dir_all(unit.parent().unwrap_or(&unit))?;
        fs::write(&unit, text)?;
    } else if fs::read_to_string(&unit)? != text {
        println!("{} is another one than this Boite would write, and stays as it is.", unit.display());
    }
    println!(
        "To keep it running, from now on and after each start of this machine:\n  \
         systemctl --user daemon-reload\n  \
         systemctl --user enable --now boite3\n  \
         loginctl enable-linger"
    );
    Ok(())
}
