//! What is left of a window that broke: `shell-error.log` says when, why and where, and the next window tells where that
//! file is.

use std::{
    backtrace::Backtrace,
    fs::{self, File},
    io::Write,
    panic,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    thread::{self, Thread},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LOG: &str = "shell-error.log";
/// There when the last window broke, until the next one said so.
const MARK: &str = "shell-broke";
/// Beyond this the window does not answer.
const FROZEN: Duration = Duration::from_secs(5);
/// Between two looks at a frame that is being made.
const LOOK: Duration = Duration::from_secs(1);
/// What a computer that slept looks like to one that waits.
const SLEPT: Duration = Duration::from_secs(2);
/// When a window that stays frozen is written about again, in seconds.
const AGAIN: [u64; 3] = [30, 120, 600];

/// Has a panic of any thread written down.
pub fn watch(folder: &Path) {
    let (folder, before) = (folder.to_path_buf(), panic::take_hook());
    panic::set_hook(Box::new(move |what| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("without a name");
        write(&folder, &format!("panic in thread {name}: {what}\n{}", Backtrace::force_capture()));
        mark(&folder);
        before(what);
    }));
}

/// Adds this to what went wrong.
pub fn write(folder: &Path, what: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let version = env!("CARGO_PKG_VERSION");
    let line = format!("[unix {now}] Boite {version} on {}: {what}\n", std::env::consts::OS);
    let written = fs::create_dir_all(folder)
        .and_then(|()| File::options().create(true).append(true).open(folder.join(LOG)))
        .and_then(|mut log| log.write_all(line.as_bytes()));
    if written.is_err() {
        eprintln!("{line}");
    }
}

/// The next window has something to say.
pub fn mark(folder: &Path) {
    let _ = fs::write(folder.join(MARK), "");
}

/// Where it is written why the last window broke, once.
pub fn last(folder: &Path) -> Option<PathBuf> {
    fs::remove_file(folder.join(MARK)).ok().map(|()| folder.join(LOG))
}

/// Sees that no frame takes too long. It sleeps for as long as the window does.
#[derive(Clone)]
pub struct Watch {
    seen: Arc<Seen>,
    thread: Thread,
}

struct Seen {
    began: Instant,
    /// When the frame being made began, in milliseconds since then, or 0.
    since: AtomicU64,
    /// Whether nothing was drawn for a while, and the watch has to be woken.
    asleep: AtomicU64,
    /// What a person asked for last, without a word of what they wrote.
    last: Mutex<String>,
}

impl Watch {
    pub fn begin(folder: PathBuf) -> std::io::Result<Self> {
        let seen = Arc::new(Seen {
            began: Instant::now(),
            since: AtomicU64::new(0),
            asleep: AtomicU64::new(0),
            last: Mutex::default(),
        });
        let looks = seen.clone();
        let thread = thread::Builder::new().name("watch".into()).spawn(move || looks.look(&folder))?;
        Ok(Self { seen, thread: thread.thread().clone() })
    }

    /// A frame begins. It ends with what this gives.
    pub fn frame(&self) -> Frame {
        self.seen.since.store(self.seen.now().max(1), Relaxed);
        if self.seen.asleep.swap(0, Relaxed) == 1 {
            self.thread.unpark();
        }
        Frame(self.seen.clone())
    }

    /// Remembers what a person asked for: only which kind of thing it was.
    pub fn asked(&self, what: &impl std::fmt::Debug) {
        if let Ok(mut last) = self.seen.last.lock() {
            *last = format!("{what:?}").chars().take_while(|letter| letter.is_alphanumeric()).collect();
        }
    }
}

pub struct Frame(Arc<Seen>);

impl Drop for Frame {
    fn drop(&mut self) {
        self.0.since.store(0, Relaxed);
    }
}

impl Seen {
    fn now(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn look(&self, folder: &Path) {
        let (mut quiet, mut told) = (0, None::<(u64, usize)>);
        loop {
            let before = Instant::now();
            thread::sleep(LOOK);
            let since = self.since.load(Relaxed);
            // The time that the computer slept is not the fault of the window.
            if before.elapsed() > LOOK + SLEPT && since != 0 {
                let _ = self.since.compare_exchange(since, self.now(), Relaxed, Relaxed);
                continue;
            }
            if let Some((frozen, _)) = told
                && since != frozen
            {
                let took = self.now().saturating_sub(frozen) / 1000;
                write(folder, &format!("the window answers again after {took} s"));
                let _ = fs::remove_file(folder.join(MARK));
                told = None;
            }
            let stuck = Duration::from_millis(if since == 0 { 0 } else { self.now().saturating_sub(since) });
            if stuck > FROZEN {
                let said = told.map_or(0, |(_, said)| said);
                let due = said.checked_sub(1).map_or(0, |said| {
                    AGAIN.get(said).copied().unwrap_or_else(|| 1800 * (said - AGAIN.len() + 1) as u64)
                });
                if stuck.as_secs() >= due {
                    let last = self.last.lock().map(|last| last.clone()).unwrap_or_default();
                    let after = if last.is_empty() { "nothing".into() } else { last };
                    let still = if said == 0 { "" } else { "still " };
                    write(
                        folder,
                        &format!(
                            "the window is {still}frozen for {} s, the last thing asked was {after}",
                            stuck.as_secs()
                        ),
                    );
                    mark(folder);
                    told = Some((since, said + 1));
                }
            }
            quiet = if since == 0 { quiet + 1 } else { 0 };
            if quiet > 2 && told.is_none() {
                quiet = 0;
                self.asleep.store(1, Relaxed);
                // One that began meanwhile saw nobody asleep.
                if self.since.load(Relaxed) == 0 {
                    thread::park();
                }
                self.asleep.store(0, Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_that_takes_too_long_is_written_down() {
        let folder = std::env::temp_dir().join(format!("boite-frozen-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let written = || fs::read_to_string(folder.join(LOG)).unwrap_or_default();
        let until = |done: &dyn Fn() -> bool| {
            let began = Instant::now();
            while !done() {
                assert!(began.elapsed() < Duration::from_secs(60), "never written: {}", written());
                thread::sleep(Duration::from_millis(20));
            }
        };
        let watch = Watch::begin(folder.clone()).unwrap();
        watch.asked(&"Settings(1)");
        let frame = watch.frame();
        until(&|| written().contains("the window is frozen") && folder.join(MARK).exists());
        drop(frame);
        // The line is written before the mark goes.
        until(&|| written().contains("the window answers again") && !folder.join(MARK).exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
