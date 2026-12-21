//! Windows.

use crate::frame::Exit;
use anyhow::{Context, Result};
use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};
use tokio::{
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
    process::Command,
};

pub type Stream = NamedPipeClient;

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A folder nobody but this user can look into, as every folder of a profile is.
pub fn private_folder(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Pipes live in one namespace for the whole machine, so the name says which data folder this one serves.
fn pipe(dir: &Path) -> Result<String> {
    let mut hash = DefaultHasher::new();
    dir.canonicalize()?.hash(&mut hash);
    Ok(format!(r"\\.\pipe\boite-host-{:016x}", hash.finish()))
}

pub async fn connect(dir: &Path) -> io::Result<Stream> {
    ClientOptions::new().open(pipe(dir).map_err(io::Error::other)?)
}

/// Where the core finds the host.
pub struct Listener {
    name: String,
    next: NamedPipeServer,
}

impl Listener {
    pub fn bind(dir: &Path) -> Result<Self> {
        let name = pipe(dir)?;
        let next = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .with_context(|| format!("could not listen on {name}"))?;
        Ok(Self { name, next })
    }

    pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
        self.next.connect().await?;
        let next = ServerOptions::new().create(&self.name)?;
        Ok(std::mem::replace(&mut self.next, next))
    }
}

/// Starts the host so that nothing ends it with the core: no console, no pipe back.
pub fn detached(program: &Path, dir: &Path) -> io::Result<()> {
    let log = fs::File::create(dir.join("host.log"))?;
    let mut command = std::process::Command::new(program);
    command.arg("host").arg(dir).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP).spawn().map(drop)
}

pub fn own_group(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
}

/// Windows has no polite way to end a process without a window, so `grace` is only for its own cleaning up.
pub fn kill(pid: u32, grace: Duration) {
    tokio::spawn(async move {
        tokio::time::sleep(grace).await;
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &pid.to_string()]).creation_flags(CREATE_NO_WINDOW);
        let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().await;
    });
}

/// The files a program of that name can be.
pub fn names(program: &str) -> impl Iterator<Item = String> + use<> {
    let endings = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let program = program.to_string();
    let named = Path::new(&program).extension().is_some().then(|| program.clone());
    let endings: Vec<_> = endings.split(';').map(|ending| format!("{program}{}", ending.to_lowercase())).collect();
    named.into_iter().chain(endings)
}

pub fn is_program(path: &Path) -> bool {
    path.is_file()
}

pub fn exit(status: ExitStatus) -> Exit {
    Exit { code: status.code(), signal: None }
}
