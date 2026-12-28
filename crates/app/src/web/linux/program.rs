//! The program that draws the pages: found beside this one, started with the first page, and ended with the last one.
//! It hears us through its input alone, whose end is its own: it goes with this window however that goes.

use super::{Heard, card};
use egui::{Color32, ColorImage, mutex::Mutex};
use page::{Ask, Said};
use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
};

const NAME: &str = "boite-page";
const WEBKIT: &str = "libwebkit2gtk-4.1.so.0";
/// The most that it says at once: what a page of ours says, written for JSON.
const LONGEST: u64 = 4 * super::super::MOST as u64;
/// What it knows of this computer and of the session, by how the names begin. Nothing of ours is among them.
const KNOWS: [&str; 40] = [
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "LANG",
    "LANGUAGE",
    "LC_",
    "TZ",
    "TMPDIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_",
    "DBUS_SESSION_BUS_ADDRESS",
    "DESKTOP_SESSION",
    "GDK_",
    "GTK_",
    "GIO_",
    "GSETTINGS_",
    "GST_",
    "WEBKIT_",
    "JSC_",
    "LD_LIBRARY_PATH",
    "LIBGL_",
    "MESA_",
    "__",
    "DRI_",
    "GALLIUM_",
    "GBM_",
    "EGL_",
    "LIBVA_",
    "VDPAU_",
    "PULSE_",
    "PIPEWIRE_",
    "ALSA_",
    "FONTCONFIG_",
    "XCURSOR_",
    "NO_AT_BRIDGE",
    "SSL_CERT_",
    "no_proxy",
];
const PROXIES: [&str; 7] =
    ["http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"];

/// Where it is, if it came with this one. Cargo puts a test somewhere below the folder of the programs.
pub fn path() -> Option<PathBuf> {
    let own = env::current_exe().ok()?;
    let above = if cfg!(debug_assertions) { usize::MAX } else { 1 };
    own.ancestors().skip(1).take(above).map(|folder| folder.join(NAME)).find(|path| path.is_file())
}

/// Whether the computer has WebKitGTK, or the package this one came in: the loader of the system knows where.
pub fn has_webkit(program: &Path) -> bool {
    let cache = fs::read("/etc/ld.so.cache").unwrap_or_default();
    if cache.windows(WEBKIT.len()).any(|name| name == WEBKIT.as_bytes()) {
        return true;
    }
    let beside = program.parent().and_then(Path::parent).map(|root| root.join("lib"));
    let named = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
    let usual = ["/usr/lib", "/usr/lib64", "/usr/local/lib"].map(PathBuf::from);
    beside.into_iter().chain(env::split_paths(&named)).chain(usual).any(|folder| folder.join(WEBKIT).is_file())
}

type Hears = Box<dyn Fn(Heard) + Send>;

pub struct Program {
    asks: Sender<(u32, Ask)>,
    hears: Arc<Mutex<HashMap<u32, Hears>>>,
    next: AtomicU32,
    runs: Arc<AtomicBool>,
}

impl Program {
    pub fn start(path: &Path, keys: &str) -> io::Result<Self> {
        let mut command = Command::new(path);
        command.arg(keys).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).env_clear();
        command.envs(env::vars_os().filter(|(name, _)| name.to_str().is_some_and(is_told)));
        let drawn = card::chosen(|name| env::var_os(name));
        command.envs(drawn.iter().copied());
        let mut child = command.spawn()?;
        let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let (asks, asked) = channel::<(u32, Ask)>();
        // One that is slow to hear holds nobody but this thread.
        thread::spawn(move || {
            for one in asked {
                let mut line = serde_json::to_vec(&one).unwrap_or_default();
                line.push(b'\n');
                if to.write_all(&line).is_err() {
                    break;
                }
            }
        });
        let hears = Arc::<Mutex<HashMap<u32, Hears>>>::default();
        let runs = Arc::new(AtomicBool::new(true));
        let (told, ran) = (hears.clone(), runs.clone());
        thread::spawn(move || {
            let (id, mut from) = (child.id(), BufReader::new(from));
            while let Some((page, said)) = line(&mut from) {
                let Some(heard) = read(id, said) else { break };
                if let Some(hears) = told.lock().get(&page) {
                    hears(heard);
                }
            }
            ran.store(false, Ordering::Release);
            // Only one that says nothing more is waited for, and one that said what no page says is ended.
            let _ = child.kill();
            let again = child.wait().is_ok_and(|ended| card::failed(drawn, ended));
            told.lock().values().for_each(|hears| hears(if again { Heard::Again } else { Heard::Said(Said::Broke) }));
        });
        Ok(Self { asks, hears, next: AtomicU32::new(0), runs })
    }

    pub fn runs(&self) -> bool {
        self.runs.load(Ordering::Acquire)
    }

    /// A page that is not there yet, and who hears of it.
    pub fn open(&self, hears: impl Fn(Heard) + Send + 'static) -> u32 {
        let page = self.next.fetch_add(1, Ordering::Relaxed);
        self.hears.lock().insert(page, Box::new(hears));
        page
    }

    pub fn close(&self, page: u32) {
        self.hears.lock().remove(&page);
        self.ask(page, Ask::Close);
    }

    pub fn ask(&self, page: u32, ask: Ask) {
        // Without the program there is nothing to ask for, and its pages were told.
        let _ = self.asks.send((page, ask));
    }
}

/// Whether it is told this variable of ours. Who draws is said apart.
fn is_told(name: &str) -> bool {
    let is_known = |known: &&str| name == *known || known.ends_with('_') && name.starts_with(*known);
    (KNOWS.iter().any(is_known) || PROXIES.contains(&name)) && !card::OURS.contains(&name)
}

/// The next line that it says. None once it says nothing more, or nothing that can be read.
fn line(from: &mut impl BufRead) -> Option<(u32, Said)> {
    let mut line = Vec::new();
    from.by_ref().take(LONGEST).read_until(b'\n', &mut line).ok()?;
    serde_json::from_slice(&line).ok()
}

/// Reads the picture that this one speaks of from the memory of the program.
fn read(program: u32, said: Said) -> Option<Heard> {
    let Said::Drawn { size, file, at } = said else { return Some(Heard::Said(said)) };
    let [wide, tall] = size.map(|side| side as usize);
    let [left, top, width, height] = at.map(|side| side as usize);
    if wide.max(tall) > 16_384 || left + width > wide || top + height > tall {
        return None;
    }
    let shared = File::open(format!("/proc/{program}/fd/{file}")).ok()?;
    let mut points = Vec::with_capacity(width * height);
    let mut row = vec![0; width * 4];
    for nth in top..top + height {
        shared.read_exact_at(&mut row, ((nth * wide + left) * 4) as u64).ok()?;
        points
            .extend(row.as_chunks::<4>().0.iter().map(|[blue, green, red, _]| Color32::from_rgb(*red, *green, *blue)));
    }
    Some(Heard::Drawn([wide, tall], [left, top], ColorImage::new([width, height], points)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_no_page_says_ends_the_program() {
        let mut said = &b"[3,{\"Title\":\"Bikes\"}]\n[3,\"Open\"]\n"[..];
        assert_eq!(line(&mut said), Some((3, Said::Title("Bikes".into()))));
        assert_eq!(line(&mut said), None);
        let drawn = Said::Drawn { size: [10, 10], file: 1, at: [5, 5, 10, 1] };
        assert!(read(std::process::id(), drawn).is_none(), "a picture that is larger than it is");
    }

    #[test]
    fn nothing_of_ours_is_told_to_it() {
        assert!(["HOME", "LC_ALL", "http_proxy", "WEBKIT_GST_DISABLE_GL_SINK"].into_iter().all(is_told));
        assert!(!["BOITE_DATA_DIR", "HOMELY", "WEBKIT_DISABLE_DMABUF_RENDERER"].into_iter().any(is_told));
        assert!(!has_webkit(Path::new("/nowhere/bin/boite-page")) || Path::new("/etc/ld.so.cache").exists());
    }
}
