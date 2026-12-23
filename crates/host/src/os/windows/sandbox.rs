//! The walls of a closed room on Windows: `protected-tool.exe`, which runs a program as an app that nobody gave any
//! right to, in a group of processes it cannot leave. No right of a file of this machine is ever changed for it.

use super::wide;
use crate::{
    command::{Captured, capture},
    os::{Look, look},
    sandbox::{Room, overlap},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;
use windows_sys::Win32::Security::Isolation::DeleteAppContainerProfile;

const VERSION: &str = "boite-windows-protected 2";
/// What the system answers for a profile that is not there.
const UNKNOWN_PROFILE: i32 = 0x8007_0002_u32 as i32;
/// What the trial says on a machine that keeps its empty device from an app without rights. Another way of the same
/// program lends it one.
const NO_NULL: &str = "execution.windows.probe.null-device: native call failed (5); no unprotected fallback";
const PATIENCE: Duration = Duration::from_secs(60);

pub struct Walls {
    helper: PathBuf,
    /// What tells the program from another that takes its place.
    seen: Look,
    windows: PathBuf,
    /// The name of the app it runs as, which is of this room alone.
    profile: String,
    mode: &'static str,
}

impl Walls {
    pub fn are_there() -> bool {
        program().is_some_and(|path| path.exists())
    }

    pub async fn raise(room: &Room) -> Result<Self> {
        let helper = program().context("execution.windows.helper: protected-tool.exe is required; build the userspace helper described in docs/internals/contacts.md")?;
        let helper = helper.canonicalize().context("execution.windows.helper: the helper cannot be found")?;
        let seen = look(&helper)?;
        ensure!(seen.is_file(), "execution.windows.helper: expected a canonical native helper executable");
        let windows = windows()?;
        if room.secrets.iter().any(|secret| overlap(&windows, &plain(secret)))
            || plain(&room.shown_at).starts_with(&windows)
        {
            bail!("execution.windows.runtime: credentials and checkout must be outside the public Windows runtime");
        }
        let own = room.scratch.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let mut walls = Self { helper, seen, windows, profile: format!("boite.tool.{own}"), mode: "run" };
        let (code, said, wrong) = walls.ask(room, &["--version".into()]).await?;
        ensure!(code == 0 && said == VERSION, "execution.windows.helper: expected {VERSION}; received {said}{wrong}");
        let raised = walls.build(room).await;
        if raised.is_err() {
            let _ = walls.fall();
        }
        raised.map(|()| walls)
    }

    async fn build(&mut self, room: &Room) -> Result<()> {
        let (runtime, home) = (room.scratch.join("runtime"), room.scratch.join("home"));
        fs::create_dir(&runtime)?;
        fs::create_dir_all(home.join("temp"))?;
        let trial = runtime.join("boite-native-probe.exe");
        fs::copy(&self.helper, &trial)?;
        let mut args = vec!["setup".to_string(), self.profile.clone()];
        args.extend([&room.scratch, &room.folder, &runtime, &home].map(|path| text(path)));
        args.extend(room.fixed.iter().map(|file| text(&room.folder.join(file))));
        let (code, said, wrong) = self.ask(room, &args).await?;
        let is_ready = code == 0 && said == "protected-native-prepared";
        ensure!(is_ready, "execution.windows.setup: native preparation failed ({code}): {}", wrong.trim());
        let probe = ["--probe".to_string(), text(&room.scratch.join("ambient-probe"))];
        let mut answer = self.ask_inside(room, &trial, &probe).await?;
        let said = answer.2.trim().replace("\r\n", "\n");
        if answer.0 == 125
            && answer.1.is_empty()
            && (said == NO_NULL || said == format!("{NO_NULL}\nexecution.windows.child: exit status 125"))
        {
            self.mode = "run-null-broker";
            answer = self.ask_inside(room, &trial, &probe).await?;
        }
        let (code, said, wrong) = answer;
        let wrong = wrong.trim();
        ensure!(
            code == 0 && said == VERSION,
            "execution.windows.lpac: native protected launch failed ({code}): {wrong}; no unprotected fallback"
        );
        Ok(())
    }

    pub fn command(&self, room: &Room, program: &str, args: &[String], _cwd: &Path, real: &Path) -> Result<Command> {
        let program = self.find(room, Path::new(program), real)?;
        self.inside(room, &program, args, real)
    }

    /// The file a name stands for in the room: a program of the system, or one of the project.
    fn find(&self, room: &Room, program: &Path, cwd: &Path) -> Result<PathBuf> {
        let system = self.windows.join("System32");
        let mut path = match program.components().count() {
            1 => system.join(program),
            _ => cwd.join(program),
        };
        if path.extension().is_none() {
            path.set_extension("exe");
        }
        if let Ok(inside) = path.strip_prefix(&room.shown_at) {
            path = room.folder.join(inside);
        }
        let is_exe = path.extension().is_some_and(|end| end.eq_ignore_ascii_case("exe"));
        let found = path.canonicalize().map(|found| plain(&found)).unwrap_or_default();
        let is_public = found.starts_with(&system) || found.starts_with(plain(&room.folder));
        if !is_exe || !is_public || !look(&found)?.is_file() {
            bail!(
                "execution.command: expected a captured toolchain, public System32 executable or private project executable"
            );
        }
        Ok(found)
    }

    fn inside(&self, room: &Room, program: &Path, args: &[String], cwd: &Path) -> Result<Command> {
        let mut command = self.helper(room)?;
        command.args([self.mode, &self.profile]).args([plain(cwd), plain(program)]).args(args);
        Ok(command)
    }

    fn helper(&self, room: &Room) -> Result<Command> {
        // To start it changes one of its times.
        let now = Look { changed: self.seen.changed, ..look(&self.helper)? };
        ensure!(now == self.seen, "execution.windows.helper: captured launcher bytes or file identity changed");
        let (windows, home) = (text(&self.windows), text(&room.scratch.join("home")));
        let (system, temp) = (format!(r"{windows}\System32"), format!(r"{home}\temp"));
        let mut command = Command::new(&self.helper);
        command.current_dir(plain(&room.scratch)).env_clear();
        command.env("PATH", format!("{};{system}", text(&room.scratch.join("runtime"))));
        command.env("COMSPEC", format!(r"{system}\cmd.exe"));
        command.envs([("SystemRoot", &windows), ("WINDIR", &windows), ("TEMP", &temp), ("TMP", &temp)]);
        command.envs(["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"].map(|name| (name, &home)));
        command.envs([("CI", "1"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "NUL")]);
        Ok(command)
    }

    async fn ask(&self, room: &Room, args: &[String]) -> Result<(i32, String, String)> {
        let mut command = self.helper(room)?;
        command.args(args);
        answer(command).await
    }

    async fn ask_inside(&self, room: &Room, program: &Path, args: &[String]) -> Result<(i32, String, String)> {
        answer(self.inside(room, program, args, &room.folder)?).await
    }

    /// Takes away the app of this room.
    pub fn fall(&self) -> Result<()> {
        let name = wide(&self.profile);
        // SAFETY: the name ends with a zero and outlives the call.
        let gone = unsafe { DeleteAppContainerProfile(name.as_ptr()) };
        ensure!(
            gone == 0 || gone == UNKNOWN_PROFILE,
            "execution.windows.profile.cleanup: DeleteAppContainerProfile failed ({gone})"
        );
        Ok(())
    }
}

/// A folder on the volume of the system for the rooms: an app without rights finds the way to no other.
pub fn place(wanted: &Path) -> Result<PathBuf> {
    let windows = windows()?;
    let drive = windows.components().next();
    let is_near = |path: &PathBuf| path.canonicalize().is_ok_and(|real| plain(&real).components().next() == drive);
    let local = env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("Temp"));
    let places = [Some(wanted.to_path_buf()), Some(env::temp_dir()), local];
    let place = places.into_iter().flatten().find(is_near);
    place.context("execution.windows.scratch: expected a user temporary directory on the Windows system volume")
}

fn windows() -> Result<PathBuf> {
    let folder = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    Ok(plain(&folder.canonicalize()?))
}

/// A path as programs write it: the system puts a mark before one it was asked to make plain.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.into(),
        _ => path.into(),
    }
}

fn text(path: &Path) -> String {
    plain(path).to_string_lossy().into_owned()
}

fn program() -> Option<PathBuf> {
    let named = env::var_os("BOITE_WINDOWS_SANDBOX_PATH").filter(|path| !path.is_empty()).map(PathBuf::from);
    named.or_else(|| Some(env::current_exe().ok()?.with_file_name("protected-tool.exe")).filter(|path| path.exists()))
}

/// How a command of ours ended, and what it said.
async fn answer(command: Command) -> Result<(i32, String, String)> {
    let Captured { status, stdout, stderr, .. } = capture(command, &[], PATIENCE, 64 << 10, || {}).await?;
    let text = |said: Vec<u8>| String::from_utf8_lossy(&said).into_owned();
    Ok((status.and_then(|status| status.code()).unwrap_or(-1), text(stdout), text(stderr)))
}
