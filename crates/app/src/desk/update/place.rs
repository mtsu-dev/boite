//! How a program is replaced by the next, which depends on what brought it.

use super::Why;
use crate::desk::login::ALONE;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

/// What brought this program to its computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Package {
    /// The installer of Windows.
    #[cfg(windows)]
    Setup,
    /// This folder of applications, on macOS.
    #[cfg(target_os = "macos")]
    Bundle(PathBuf),
    /// The package manager of Debian and those after it.
    #[cfg(target_os = "linux")]
    Deb,
    /// One file that runs, there.
    Image(PathBuf),
}

/// What to start once this program is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    pub program: PathBuf,
    /// It waits beside the clock.
    pub alone: bool,
}

impl Next {
    /// This program, as it was started.
    pub fn again() -> io::Result<Self> {
        let program = match Package::of_this() {
            #[cfg(target_os = "macos")]
            Some(Package::Bundle(bundle)) => bundle,
            #[cfg(target_os = "linux")]
            Some(Package::Image(image)) => image,
            _ => env::current_exe()?,
        };
        Ok(Self { program, alone: false })
    }

    pub fn start(&self) -> io::Result<()> {
        let mut start = if cfg!(target_os = "macos") {
            // The system knows it as an application only when it starts it.
            let mut open = Command::new("/usr/bin/open");
            open.arg("-n").arg(&self.program);
            open.args(self.alone.then_some("--args"));
            open
        } else {
            Command::new(&self.program)
        };
        start.args(self.alone.then_some(ALONE)).spawn().map(drop)
    }
}

impl Package {
    pub fn of_this() -> Option<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        let program = env::current_exe().ok()?;
        #[cfg(windows)]
        return program.with_file_name("uninstall.exe").exists().then_some(Self::Setup);
        #[cfg(target_os = "macos")]
        return {
            let bundle = program.ancestors().nth(3)?;
            bundle.extension().is_some_and(|end| end == "app").then(|| Self::Bundle(bundle.into()))
        };
        #[cfg(target_os = "linux")]
        {
            // Whatever an image starts has its names too: this program is one only from inside of it.
            let inside = env::var_os("APPDIR").is_some_and(|inside| program.starts_with(inside));
            if let Some(image) = env::var_os("APPIMAGE").filter(|_| inside) {
                return Some(Self::Image(image.into()));
            }
            let files = fs::read_to_string("/var/lib/dpkg/info/boite.list").ok()?;
            files.lines().any(|file| program == *file).then_some(Self::Deb)
        }
        #[cfg(target_arch = "wasm32")]
        None
    }

    /// What a release calls the one for this computer.
    pub fn platform(&self) -> String {
        let (system, processor) =
            (if cfg!(target_os = "macos") { "darwin" } else { env::consts::OS }, env::consts::ARCH);
        match self {
            #[cfg(target_os = "linux")]
            Self::Deb => format!("{system}-{processor}-deb"),
            #[cfg(windows)]
            Self::Setup => format!("{system}-{processor}"),
            #[cfg(target_os = "macos")]
            Self::Bundle(_) => format!("{system}-{processor}"),
            Self::Image(_) => format!("{system}-{processor}-appimage"),
        }
    }

    /// The name of its file, which some systems go by.
    pub const fn file(&self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::Setup => "boite-setup.exe",
            #[cfg(target_os = "macos")]
            Self::Bundle(_) => "boite.app.tar.gz",
            #[cfg(target_os = "linux")]
            Self::Deb => "boite.deb",
            Self::Image(_) => "boite.AppImage",
        }
    }

    /// Whether it keeps a core from starting by itself, and would wait for a lock that this program holds.
    pub const fn locks(&self) -> bool {
        match self {
            #[cfg(windows)]
            Self::Setup => true,
            _ => false,
        }
    }

    /// Puts what is in `file` in the place of this program. Gives what to start then, when it does not start itself.
    pub fn put(&self, file: &Path, alone: bool) -> Result<Option<Next>, Why> {
        match self {
            #[cfg(windows)]
            Self::Setup => {
                use std::os::windows::process::CommandExt;
                // It closes this program, and starts the one it brought.
                let alone = if alone { format!(" {ALONE}") } else { String::new() };
                Command::new(file).raw_arg(format!("/S /UPDATE /R /ARGS{alone}")).spawn()?;
                Ok(None)
            }
            #[cfg(target_os = "macos")]
            Self::Bundle(bundle) => {
                unpack(file, bundle)?;
                Ok(Some(Next { program: bundle.clone(), alone }))
            }
            #[cfg(target_os = "linux")]
            Self::Deb => {
                // Once it is replaced, the system says of this one that it is deleted.
                let program = env::current_exe()?;
                // The desktop asks for the password.
                let done = Command::new("pkexec").args(["dpkg", "-i"]).arg(file).output()?;
                match done.status.code() {
                    Some(0) => Ok(Some(Next { program, alone })),
                    Some(126 | 127) => Err(Why::Refused),
                    _ => Err(Why::Place(String::from_utf8_lossy(&done.stderr).trim().into())),
                }
            }
            Self::Image(image) => {
                // Beside it, so that the one takes the place of the other at once.
                let next = image.with_extension("next");
                fs::copy(file, &next)?;
                fs::set_permissions(&next, image.metadata()?.permissions())?;
                fs::rename(&next, image).inspect_err(|_| drop(fs::remove_file(&next)))?;
                Ok(Some(Next { program: image.clone(), alone }))
            }
        }
    }
}

/// Unpacks the application beside the one there, then changes the two. The first comes back when that fails.
#[cfg(target_os = "macos")]
fn unpack(file: &Path, bundle: &Path) -> Result<(), Why> {
    let odd = || Why::Odd("there is no application in it".into());
    let (beside, name) = (bundle.parent().ok_or_else(odd)?, bundle.file_name().ok_or_else(odd)?);
    let room = beside.join(format!(".boite-next-{}", std::process::id()));
    fs::create_dir(&room)?;
    let changed = || {
        let done = Command::new("/usr/bin/tar").arg("-xzf").arg(file).arg("-C").arg(&room).output()?;
        if !done.status.success() {
            return Err(Why::Place(String::from_utf8_lossy(&done.stderr).trim().into()));
        }
        let mut inside = fs::read_dir(&room)?.flatten().map(|entry| entry.path());
        let next = inside.find(|path| path.join("Contents/Info.plist").is_file()).ok_or_else(odd)?;
        let before = room.join("before").with_extension("app");
        fs::rename(bundle, &before)?;
        if let Err(error) = fs::rename(next, beside.join(name)) {
            fs::rename(&before, bundle)?;
            return Err(error.into());
        }
        Ok(())
    };
    let changed = changed();
    let _ = fs::remove_dir_all(&room);
    changed
}
