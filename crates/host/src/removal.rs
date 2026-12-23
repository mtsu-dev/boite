//! Folders that go, with all that is in them.

use crate::os;
use std::{
    fs, io,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

/// How long the processes that are ending have to let go of a folder.
const LEAVE: Duration = Duration::from_secs(2);

/// Removes a folder where programs worked. Windows keeps it for as long as one of them is there, and any system does
/// when one of them made a folder in it that nobody may read. It takes [`LEAVE`] at most, off the loop of the core.
pub fn remove_folder(folder: &Path) -> io::Result<()> {
    let start = Instant::now();
    let mut is_open = false;
    loop {
        let removed = fs::remove_dir_all(folder);
        match &removed {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) if !is_open => {
                is_open = true;
                os::open_up(folder);
            }
            Err(error) if os::is_held(error) && start.elapsed() < LEAVE => sleep(Duration::from_millis(50)),
            _ => return removed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        process::{self, Command, Stdio},
    };

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = env::temp_dir().join(format!("boite-removal-{name}-{}", process::id()));
        fs::create_dir_all(folder.join("inside")).unwrap();
        folder
    }

    #[test]
    fn a_folder_goes_once_its_last_process_has_left() {
        let folder = folder("held");
        let mut held = Command::new(env::current_exe().unwrap());
        held.args(["--ignored", "removal::tests::stays_for_a_moment"]).current_dir(folder.join("inside"));
        let mut held = held.stdout(Stdio::null()).spawn().unwrap();
        // It works in its folder from its first moment.
        let start = Instant::now();
        remove_folder(&folder).unwrap();
        assert!(!folder.exists() && start.elapsed() < LEAVE);
        held.wait().unwrap();
        remove_folder(&folder).unwrap();
    }

    #[test]
    #[ignore = "it is what the test above starts"]
    fn stays_for_a_moment() {
        sleep(Duration::from_millis(400));
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_nobody_may_read_goes_too() {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("closed");
        fs::create_dir(folder.join("inside/more")).unwrap();
        fs::set_permissions(folder.join("inside"), fs::Permissions::from_mode(0o000)).unwrap();
        remove_folder(&folder).unwrap();
        assert!(!folder.exists());
    }
}
