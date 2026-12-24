//! Where the core lives: the data directory it is told to use, and the
//! command line that starts it, from the sidecar, a repository build or its
//! sources.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::channel::Channel;
use crate::platform::default_data_dir;

/// The command line that starts the core.
#[derive(Clone, Debug)]
pub(super) struct CoreCommand {
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) working_directory: Option<PathBuf>,
}

impl CoreCommand {
    pub(super) fn bundle_hash(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        let entry = self.args.iter().find(|arg| arg.ends_with(".js"))?;
        let mut file = File::open(entry).ok()?;
        let mut hash = Sha256::new();
        let mut chunk = [0; 64 * 1024];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => hash.update(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        Some(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

fn data_dir(channel: Channel) -> Result<PathBuf, String> {
    match std::env::var("BOITE_DATA_DIR") {
        Ok(value) if !value.trim().is_empty() => Ok(PathBuf::from(value.trim())),
        _ => default_data_dir(channel),
    }
}

/// `data_dir` for `run()`: an unresolvable `%APPDATA%` (or `HOME`) no longer
/// panics before any window exists. The OS temp directory is the fallback,
/// present on every platform this ships to, so the shell still starts and
/// says, in a line an attached terminal or log redirection can show, why its
/// data now lives there instead.
pub(crate) fn resolve_data_dir(channel: Channel) -> PathBuf {
    match data_dir(channel) {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("[shell] {error}; falling back to a data directory under the OS temp directory");
            std::env::temp_dir().join(channel.data_dir_name())
        }
    }
}

fn repo_root() -> Option<PathBuf> {
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            starts.push(parent.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }

    for start in starts {
        let mut current: Option<&Path> = Some(start.as_path());
        while let Some(directory) = current {
            if let Ok(text) = std::fs::read_to_string(directory.join("package.json")) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                    if value.get("name").and_then(serde_json::Value::as_str) == Some("boite") {
                        return Some(directory.to_path_buf());
                    }
                }
            }
            current = directory.parent();
        }
    }
    None
}

/// The sidecar beside this executable and the arguments that make it the core.
/// A `core/main.js` beside it means the sidecar is the Bun runtime under the
/// core's name (the Windows installer, see `stage-sidecar.ts`) and the bundle is
/// its script, with its Workers beside it; without one the sidecar is the core
/// and takes nothing. The Rust core has no script: one that is there stayed
/// from the core before it, as an update deletes no file in use.
fn sidecar() -> Result<Option<(PathBuf, Vec<String>)>, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let name = if cfg!(windows) {
        "boite-core.exe"
    } else {
        "boite-core"
    };
    let directory = exe.parent().ok_or("the shell executable has no parent directory")?;
    let path = directory.join(name);
    if !path.exists() { return Ok(None); }
    let args = bundle_args(directory, env!("BOITE_PACKED_CORE"));
    #[cfg(windows)]
    if !args.is_empty() { check_workers(directory)?; }
    Ok(Some((path, args)))
}

fn bundle_args(directory: &Path, packed: &str) -> Vec<String> {
    let bundle = directory.join("core").join("main.js");
    if packed != "rust" && bundle.is_file() {
        vec![bundle.display().to_string()]
    } else {
        Vec::new()
    }
}

#[cfg(any(windows, test))]
fn check_workers(directory: &Path) -> Result<(), String> {
    for name in ["jobs-worker.js", "guard-worker.js", "artifact-retention-worker.js"] {
        let worker = directory.join(name);
        if !worker.is_file() {
            return Err(format!("missing core worker: {}. Reinstall or run bun run stage:core", worker.display()));
        }
    }
    Ok(())
}

/// In order: `BOITE_CORE_COMMAND`, the `boite-core` sidecar next to this
/// executable, then what a repository above it has: the Rust core it built, or
/// with `ts` in its `boite.core` the bundle of the TypeScript one, or its sources.
/// Whatever the source, the channel and the data directory ride on the argv:
/// the core writes its `core.json` in the directory this shell then reads.
pub(super) fn core_command(channel: Channel, directory: &Path) -> Result<CoreCommand, String> {
    let (program, mut args, working_directory) = core_program()?;
    args.extend(core_args(channel, directory));
    Ok(CoreCommand { program, args, working_directory })
}

/// What the shell appends to the core's argv. `--data-dir` is the directory the
/// shell resolved, so a fallback the shell took (no `%LOCALAPPDATA%`, a
/// `BOITE_DATA_DIR` padded with spaces) is the core's too.
pub(super) fn core_args(channel: Channel, directory: &Path) -> Vec<String> {
    let mut args = channel.core_args();
    args.extend(["--data-dir".to_string(), directory.display().to_string()]);
    args
}

/// Where the core comes from, with no opinion on the channel.
fn core_program() -> Result<(String, Vec<String>, Option<PathBuf>), String> {
    if let Ok(raw) = std::env::var("BOITE_CORE_COMMAND") {
        let mut parts = raw.split_whitespace().map(str::to_string);
        let program = parts
            .next()
            .ok_or_else(|| "BOITE_CORE_COMMAND is set but empty".to_string())?;
        return Ok((program, parts.collect(), None));
    }

    if let Some((path, args)) = sidecar()? {
        return Ok((path.display().to_string(), args, None));
    }

    let repo = repo_root().ok_or_else(|| {
        "no boite-core sidecar next to the executable, and no package.json named \"boite\" above it"
            .to_string()
    })?;
    if env!("BOITE_PACKED_CORE") == "rust" {
        let program = built_core(&repo)?;
        return Ok((program.display().to_string(), vec!["core".to_string()], Some(repo)));
    }
    let core = repo.join("packages").join("core");
    let bundle = core.join("dist").join("main.js");
    let entry = if bundle.exists() {
        bundle
    } else {
        core.join("src").join("main.ts")
    };
    Ok((
        "bun".to_string(),
        vec!["run".to_string(), entry.display().to_string()],
        Some(repo),
    ))
}

/// The Rust core a repository has built: the debug build, or the release one when only that one is there.
fn built_core(repo: &Path) -> Result<PathBuf, String> {
    let name = if cfg!(windows) { "boite.exe" } else { "boite" };
    let builds = ["debug", "release"].map(|profile| repo.join("target").join(profile).join(name));
    let expected = builds[0].display().to_string();
    builds.into_iter().find(|build| build.is_file()).ok_or_else(|| {
        format!("no boite-core sidecar next to the executable, and no core at {expected}: run `cargo build -p boite-cli` in {}, or `bun run stage:core` for the one that ships", repo.display())
    })
}

/// A core built in the repository has no UI beside it: it serves the one the repository built.
pub(super) fn serve_repository_ui(command: &mut Command, repo: &Path) {
    let ui = repo.join("packages").join("ui").join("dist");
    if ui.join("index.html").is_file() && std::env::var_os("BOITE_UI_DIR").filter(|value| !value.is_empty()).is_none() {
        command.env("BOITE_UI_DIR", ui);
    }
}

/// Tauri keeps resources separate from executables on Linux and macOS.
pub(super) fn configure_core_resources(command: &mut Command, resources: &Path) {
    let ui = resources.join("ui");
    if ui.join("index.html").is_file() { command.env("BOITE_UI_DIR", ui); }
    #[cfg(not(windows))]
    if resources.join("boite").is_file()
        && Path::new(command.get_program()).is_absolute()
        && Path::new(command.get_program()).file_name().is_some_and(|name| name == "boite-core")
    {
        let executable = command.get_program().to_os_string();
        command.env("BOITE_CORE_EXECUTABLE", executable);
        if std::env::var_os("BOITE_CLI_DIR").filter(|value| !value.is_empty()).is_none() {
            command.env("BOITE_CLI_DIR", resources);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sidecar_workers_are_required() {
        let directory = std::env::temp_dir().join(format!("boite-workers-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        assert!(super::check_workers(&directory).unwrap_err().contains("jobs-worker.js"));
        std::fs::write(directory.join("jobs-worker.js"), "").unwrap();
        assert!(super::check_workers(&directory).unwrap_err().contains("guard-worker.js"));
        std::fs::write(directory.join("guard-worker.js"), "").unwrap();
        assert!(super::check_workers(&directory).unwrap_err().contains("artifact-retention-worker.js"));
        std::fs::write(directory.join("artifact-retention-worker.js"), "").unwrap();
        assert!(super::check_workers(&directory).is_ok());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_bundle_beside_the_sidecar_becomes_its_script() {
        let directory = std::env::temp_dir().join(format!("boite-bundle-{}", std::process::id()));
        std::fs::create_dir_all(directory.join("core")).unwrap();
        assert!(super::bundle_args(&directory, "ts").is_empty());
        std::fs::write(directory.join("core").join("main.js"), "").unwrap();
        assert_eq!(super::bundle_args(&directory, "ts"), vec![directory.join("core").join("main.js").display().to_string()]);
        // With it, no core that runs would be this app's own: each start would end the one at work with its agents.
        assert!(super::bundle_args(&directory, "rust").is_empty());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_repository_gives_the_core_it_built_or_says_what_to_build() {
        let repo = std::env::temp_dir().join(format!("boite-built-{}", std::process::id()));
        let name = if cfg!(windows) { "boite.exe" } else { "boite" };
        let refusal = super::built_core(&repo).unwrap_err();
        assert!(refusal.contains("cargo build -p boite-cli") && refusal.contains("bun run stage:core"), "{refusal}");
        for profile in ["release", "debug"] {
            let build = repo.join("target").join(profile).join(name);
            std::fs::create_dir_all(build.parent().unwrap()).unwrap();
            std::fs::write(&build, "").unwrap();
            assert_eq!(super::built_core(&repo).unwrap(), build);
        }
        std::fs::remove_dir_all(repo).unwrap();
    }

    #[test]
    fn the_installed_entry_bundle_hash_changes_with_its_content() {
        let directory = std::env::temp_dir().join(format!("boite-hash-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let entry = directory.join("main.js");
        std::fs::write(&entry, "abc").unwrap();
        let command = CoreCommand { program: "bun".to_string(), args: vec![entry.display().to_string()], working_directory: None };
        assert_eq!(command.bundle_hash().as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        std::fs::write(&entry, "different").unwrap();
        assert_ne!(command.bundle_hash().as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        let bytes = vec![b'a'; 128 * 1024 + 1];
        std::fs::write(&entry, &bytes).unwrap();
        assert_eq!(command.bundle_hash().as_deref(), Some("7e009ea4ef882e385b3c0bcbbfa8d009bb0a633bdd764415c09182ee0e75da73"));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_core_is_told_the_data_directory_the_shell_resolved() {
        let directory = Path::new("C:/Users/x/AppData/Local/boite2 dev");
        let expected = ["--data-dir".to_string(), directory.display().to_string()];
        assert_eq!(core_args(Channel::Stable, directory), expected);
        let dev = core_args(Channel::Dev, directory);
        assert_eq!(dev[..2], ["--channel".to_string(), "dev".to_string()]);
        assert!(dev.ends_with(&expected));
    }
}
