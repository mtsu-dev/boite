//! What a package has for its core besides the program: the pages that a browser and a phone read, and the command of the
//! agents. A package keeps them where its system wants them, and a core only looks beside itself.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use tokio::process::Command;

const PAGES: &str = "ui";
const FIRST: &str = "ui/index.html";
/// The command that the agents and a terminal run.
const COMMAND: &str = "boite";
/// Where the parts of an AppImage are put, in the folder of the core: it goes on when the window closes, and what an
/// image holds goes with the window.
const OUT: &str = "appimage-runtime";

/// The core to start, and the folder of its parts when a package has them.
pub struct Parts {
    pub core: PathBuf,
    folder: Option<PathBuf>,
}

impl Parts {
    /// Those of this core, out of the image it may be in.
    pub fn of(core: &Path, data: &Path) -> io::Result<Self> {
        let Some(folder) = folder(core) else { return Ok(Self { core: core.into(), folder: None }) };
        let (mount, image) = (env::var_os("APPDIR"), env::var_os("APPIMAGE"));
        if let (Some(mount), Some(image)) = (mount, image)
            && core.starts_with(mount)
        {
            let folder = take_out(core, &folder, Path::new(&image), &data.join(OUT))?;
            return Ok(Self { core: folder.join(name(core)), folder: Some(folder) });
        }
        Ok(Self { core: core.into(), folder: Some(folder) })
    }

    /// Tells the core where they are.
    pub fn tell(&self, command: &mut Command) {
        let Some(folder) = &self.folder else { return };
        command.env("BOITE_UI_DIR", folder.join(PAGES));
        // On Windows the command is beside the core.
        if cfg!(not(windows)) && folder.join(COMMAND).is_file() {
            command.env("BOITE_CORE_EXECUTABLE", &self.core);
            if env::var_os("BOITE_CLI_DIR").is_none_or(|named| named.is_empty()) {
                command.env("BOITE_CLI_DIR", folder);
            }
        }
    }
}

fn name(core: &Path) -> &Path {
    core.file_name().map_or(core, Path::new)
}

/// Where the package of this core keeps them, if it is in one.
fn folder(core: &Path) -> Option<PathBuf> {
    let beside = core.parent()?;
    let folder = if cfg!(target_os = "macos") {
        beside.parent()?.join("Resources")
    } else if cfg!(target_os = "linux") {
        beside.parent()?.join("lib/Boite")
    } else {
        beside.into()
    };
    folder.join(FIRST).is_file().then_some(folder)
}

/// Copies the core and its parts out of this image, whole or not at all, and lets go of those of another.
fn take_out(core: &Path, parts: &Path, image: &Path, out: &Path) -> io::Result<PathBuf> {
    let about = fs::metadata(image)?;
    let changed = about.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let folder = out.join(format!("{}-{:x}-{changed:x}", super::finder::release(), about.len()));
    if !folder.join(name(core)).is_file() {
        fs::create_dir_all(out)?;
        let half = out.join(format!(".{}", std::process::id()));
        let copied = copy_parts(core, parts, &half).and_then(|()| fs::rename(&half, &folder));
        if copied.is_err() {
            let _ = fs::remove_dir_all(&half);
        }
        copied?;
    }
    // No core of this folder runs now, or this one would not start.
    for other in fs::read_dir(out)?.flatten().map(|other| other.path()).filter(|other| *other != folder) {
        let _ = fs::remove_dir_all(other);
    }
    Ok(folder)
}

fn copy_parts(core: &Path, parts: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    fs::copy(core, to.join(name(core)))?;
    fs::copy(parts.join(COMMAND), to.join(COMMAND))?;
    copy_tree(&parts.join(PAGES), &to.join(PAGES))
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for one in fs::read_dir(from)? {
        let one = one?.path();
        let to = to.join(name(&one));
        if one.is_dir() {
            copy_tree(&one, &to)?;
        } else {
            fs::copy(&one, to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_knows_the_parts_of_its_package_and_keeps_them_when_the_image_is_gone() {
        let room = env::temp_dir().join(format!("boite-parts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&room);
        let (inside, image) = (room.join("package"), room.join("Boite.AppImage"));
        let core = inside.join(if cfg!(target_os = "macos") { "MacOS/boite-core" } else { "bin/boite-core" });
        let parts = match env::consts::OS {
            "macos" => inside.join("Resources"),
            "linux" => inside.join("lib/Boite"),
            _ => inside.join("bin"),
        };
        fs::create_dir_all(core.parent().unwrap()).unwrap();
        fs::create_dir_all(parts.join("ui/assets")).unwrap();
        fs::write(&core, "core").unwrap();
        fs::write(&image, "image").unwrap();
        assert!(folder(&core).is_none(), "no page is there yet");
        fs::write(parts.join(FIRST), "first").unwrap();
        fs::write(parts.join("ui/assets/one.js"), "one").unwrap();
        assert_eq!(folder(&core).as_ref(), Some(&parts));

        let out = room.join("data").join(OUT);
        assert!(take_out(&core, &parts, &image, &out).is_err(), "the command is missing");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0, "nothing by halves");
        fs::write(parts.join(COMMAND), "command").unwrap();
        fs::create_dir(out.join("older")).unwrap();
        let folder = take_out(&core, &parts, &image, &out).unwrap();
        fs::remove_dir_all(&inside).unwrap();
        assert_eq!(fs::read(folder.join("boite-core")).unwrap(), b"core");
        assert_eq!(fs::read(folder.join("ui/assets/one.js")).unwrap(), b"one");
        assert_eq!(fs::read_dir(&out).unwrap().count(), 1, "the older one is gone");

        let told = Parts { core: folder.join("boite-core"), folder: Some(folder.clone()) };
        let mut command = Command::new(&told.core);
        told.tell(&mut command);
        let said: Vec<_> = command.as_std().get_envs().filter_map(|(name, value)| Some((name, value?))).collect();
        assert!(said.contains(&("BOITE_UI_DIR".as_ref(), folder.join("ui").as_os_str())));
        assert_eq!(said.iter().any(|(name, _)| *name == "BOITE_CORE_EXECUTABLE"), cfg!(not(windows)));
        fs::remove_dir_all(room).unwrap();
    }
}
