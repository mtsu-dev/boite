//! One window for each data folder. The system holds `shell.lock` for it, and lets go of it however the window ends. A
//! second start asks the first to show itself, at the address in `shell-wake`, then leaves. Both files are those of the
//! desktop app that came before this window: the two never stand beside each other on one folder.

use std::{
    fs::{self, File, TryLockError},
    hash::{BuildHasher, RandomState},
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

const LOCK: &str = "shell.lock";
const WAKE: &str = "shell-wake";
/// How long the first may take to answer, or to be gone.
const PATIENCE: Duration = Duration::from_secs(5);
const ANSWERS: Duration = Duration::from_secs(1);

pub struct Instance {
    /// Nothing where the folder cannot hold a lock: two windows are better than none.
    _lock: Option<File>,
    folder: PathBuf,
    /// Where a second start knocks, until the window is there to hear it.
    door: Mutex<Option<TcpListener>>,
}

impl Instance {
    /// Nothing when another window has this folder, and shows itself unless this start is that of nobody.
    pub fn claim(folder: &Path, shows: bool) -> Option<Self> {
        let began = Instant::now();
        loop {
            match lock(folder) {
                Ok(None) if !shows || wake(folder).is_ok() || began.elapsed() > PATIENCE => return None,
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                Ok(lock) => return Some(Self::of(lock, folder)),
                Err(error) => {
                    eprintln!("boite: no lock in {}: {error}", folder.display());
                    return Some(Self::of(None, folder));
                }
            }
        }
    }

    fn of(lock: Option<File>, folder: &Path) -> Self {
        // One that knocks before the window can answer waits in the queue of the system.
        let door = lock.as_ref().and_then(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok());
        Self { _lock: lock, folder: folder.into(), door: Mutex::new(door) }
    }

    /// Calls `show` each time another start asks for the window.
    pub fn listen(&self, show: impl Fn() + Send + 'static) -> io::Result<()> {
        let Some(door) = self.door.lock().ok().and_then(|mut door| door.take()) else { return Ok(()) };
        // Nobody guesses it, and whoever reads it may read all of the folder.
        let token = format!("{:016x}{:016x}", RandomState::new().hash_one(0), RandomState::new().hash_one(1));
        let next = self.folder.join(format!("{WAKE}.tmp"));
        fs::write(&next, format!("{} {token}", door.local_addr()?.port()))?;
        fs::rename(next, self.folder.join(WAKE))?;
        let asked = format!("show {token}");
        thread::Builder::new().name("door".into()).spawn(move || {
            for mut stream in door.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(ANSWERS));
                let mut said = Vec::new();
                let _ = (&mut stream).take(128).read_to_end(&mut said);
                if said == asked.as_bytes() {
                    show();
                    let _ = stream.write_all(b"ok");
                }
            }
        })?;
        Ok(())
    }
}

/// Nothing when another process has it.
fn lock(folder: &Path) -> io::Result<Option<File>> {
    fs::create_dir_all(folder)?;
    let file = File::options().read(true).write(true).create(true).truncate(false).open(folder.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Asks the window of this folder to show itself.
fn wake(folder: &Path) -> io::Result<()> {
    let said = fs::read_to_string(folder.join(WAKE))?;
    let wrong = || io::Error::from(io::ErrorKind::InvalidData);
    let (port, token) = said.trim().split_once(' ').ok_or_else(wrong)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse().map_err(|_| wrong())?));
    let mut stream = TcpStream::connect_timeout(&address, ANSWERS)?;
    stream.set_read_timeout(Some(ANSWERS))?;
    stream.write_all(format!("show {token}").as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = [0; 2];
    stream.read_exact(&mut answer)?;
    if &answer == b"ok" { Ok(()) } else { Err(wrong()) }
}
