//! A file of a conversation on its way to this machine: the core gives its address, and it is fetched there into the
//! downloads of the person, or into memory to be heard.

use crate::link::Link;
use api::MessageId;
use base64::{Engine, prelude::BASE64_STANDARD};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A part of a message.
pub type Which = (MessageId, usize);

/// Where it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// So many bytes of it came.
    Coming(u64),
    There(PathBuf),
    /// What was wanted of it, and why it did not come.
    Failed(Want, String),
}

/// What a person wants of a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// In the program that the system has for it.
    Open,
    Save,
    /// In its folder, once it is saved.
    Show,
    /// In the folder of its conversation.
    Keep,
    /// To hear it here, or a pause.
    Play,
    /// To hear it from this second on.
    From(f64),
    /// To play it here: its own place says what became of it.
    Film,
}

impl Want {
    /// Where a sound begins.
    pub const fn second(self) -> f64 {
        if let Self::From(second) = self { second } else { 0.0 }
    }

    pub const fn heard(self) -> bool {
        matches!(self, Self::Play | Self::From(_))
    }
}

/// What the core gives to have a file: its address there, or all of it in base64.
pub enum Source {
    Address(String),
    /// The one where a browser reads it as a page.
    Page(String),
    Whole(String),
}

impl Source {
    /// The same as the core of this computer has it, which passes on what is for another machine.
    pub fn by(self, link: &Link) -> Self {
        match self {
            Self::Address(path) => Self::Address(link.path(&path)),
            Self::Page(path) => Self::Page(link.path(&path)),
            Self::Whole(data) => Self::Whole(data),
        }
    }
}

/// How far it is.
pub enum Step {
    Given(Source),
    There(PathBuf),
    /// The names that are taken in the folder of the conversation.
    Taken(Vec<String>),
    /// All of a sound, in memory.
    Sound(Vec<u8>),
}

/// The most a sound may weigh to be heard here.
const HEAVIEST: usize = 256 << 20;

/// Has a file here, as what is wanted of it needs it.
pub fn fetched(core: &str, source: &Source, name: &str, want: Want, told: &dyn Fn(u64)) -> io::Result<Step> {
    let fill = |to: &mut dyn Write| fill(core, source, to, told);
    if want.heard() {
        let mut memory = Memory(Vec::new(), HEAVIEST);
        fill(&mut memory)?;
        return Ok(Step::Sound(memory.0));
    }
    save(name, |file| fill(file)).map(Step::There)
}

/// Writes all of it there, and says how much of it came.
pub fn fill(core: &str, source: &Source, to: &mut dyn Write, told: &dyn Fn(u64)) -> io::Result<()> {
    match source {
        Source::Address(address) | Source::Page(address) => fetch(core, address, to, told),
        Source::Whole(data) => {
            let data = data.rsplit(',').next().unwrap_or_default();
            to.write_all(&BASE64_STANDARD.decode(data).map_err(io::Error::other)?)
        }
    }
}

/// All of what the core gives at this address, in memory.
pub fn brought(core: &str, source: &Source) -> io::Result<Vec<u8>> {
    match fetched(core, source, "", Want::Play, &|_| {})? {
        Step::Sound(bytes) => Ok(bytes),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// How often what came is said.
const TOLD: Duration = Duration::from_millis(150);
/// So long without a byte is the end.
const SILENT: Duration = Duration::from_secs(30);

/// Fetches an address of the core that listens there.
fn fetch(core: &str, address: &str, to: &mut dyn Write, told: &dyn Fn(u64)) -> io::Result<()> {
    let mut stream = TcpStream::connect(core)?;
    stream.set_read_timeout(Some(SILENT))?;
    // An answer to 1.0 comes in one piece and ends with the connection.
    write!(stream, "GET {address} HTTP/1.0\r\nHost: {core}\r\n\r\n")?;
    let mut answer = BufReader::with_capacity(64 << 10, stream);
    let mut line = String::new();
    answer.read_line(&mut line)?;
    if line.split(' ').nth(1) != Some("200") {
        return Err(io::Error::other(line.trim().to_string()));
    }
    let mut size = None;
    loop {
        line.clear();
        if answer.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            size = value.trim().parse::<u64>().ok();
        }
    }
    let (mut came, mut said) = (0, Instant::now());
    loop {
        let piece = answer.fill_buf()?;
        if piece.is_empty() {
            break;
        }
        to.write_all(piece)?;
        let count = piece.len();
        came += count as u64;
        answer.consume(count);
        if said.elapsed() > TOLD {
            said = Instant::now();
            told(came);
        }
    }
    if size.is_some_and(|size| size != came) { Err(io::ErrorKind::UnexpectedEof.into()) } else { Ok(()) }
}

/// Puts what is in memory among the downloads.
pub fn put(name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    save(name, |file| file.write_all(bytes))
}

/// Puts a file among the downloads under its name, or under one like it when that is taken. Until all of it is there it
/// has another name: what is cut short is never taken for the file.
pub fn save(name: &str, fill: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<PathBuf> {
    let folder = downloads().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(&folder)?;
    save_in(&folder, &named(name), fill)
}

fn save_in(folder: &Path, name: &str, fill: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<PathBuf> {
    let (part, mut file) = free(folder, &format!("{name}.part"))?;
    let filled = fill(&mut file);
    // Windows renames neither what is open nor onto what is.
    drop(file);
    let there = filled.and_then(|()| {
        came(&part);
        let path = free(folder, name)?.0;
        fs::rename(&part, &path).inspect_err(|_| drop(fs::remove_file(&path)))?;
        Ok(path)
    });
    there.inspect_err(|_| drop(fs::remove_file(&part)))
}

/// Says that a file came from elsewhere, as a browser does: the system then warns before it runs. Not every disk can
/// keep it.
#[cfg(windows)]
fn came(path: &Path) {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
}

#[cfg(target_os = "macos")]
fn came(path: &Path) {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let mark = format!("0081;{:x};Boite;", since.as_secs());
    let mut marks = std::process::Command::new("/usr/bin/xattr");
    let _ = marks.args(["-w", "com.apple.quarantine", &mark]).arg(path).output();
}

#[cfg(not(any(windows, target_os = "macos")))]
const fn came(_: &Path) {}

/// The most bytes in a name: a system takes 255, and a number and an ending come after it.
const LONGEST: usize = 180;
/// Names of Windows for something else than a file, whatever their ending.
const RESERVED: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];

/// A name that every system takes, that leads to no other folder, and that reads as it is.
fn named(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let turns = |sign| matches!(sign, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let sign = |sign: char| if sign.is_control() || turns(sign) || "<>:\"|?*".contains(sign) { '_' } else { sign };
    let name: String = last.chars().map(sign).collect();
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() {
        return "file".into();
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_lowercase();
    let port = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    let is_port = port.is_some_and(|port| matches!(port, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"));
    let name = if is_port || RESERVED.contains(&&*stem) { format!("_{name}") } else { name.into() };
    cut(&name, LONGEST)
}

/// A name of no more bytes than this, with its ending.
pub fn cut(name: &str, most: usize) -> String {
    let (stem, ending) = split(name);
    let ending = if ending.len() < most / 2 { ending } else { "" };
    let stem = if ending.is_empty() { name } else { stem };
    let end = stem.floor_char_boundary(most - ending.len());
    if end == stem.len() { name.into() } else { format!("{}{ending}", stem[..end].trim_end()) }
}

/// A name without its ending, and the ending with its dot.
fn split(name: &str) -> (&str, &str) {
    name.split_at(name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len()))
}

fn free(folder: &Path, name: &str) -> io::Result<(PathBuf, fs::File)> {
    let (stem, ending) = split(name);
    for nth in 0..1000 {
        let path = folder.join(if nth == 0 { name.to_string() } else { format!("{stem} ({nth}){ending}") });
        match fs::File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Where the system has the person find what they saved.
fn downloads() -> Option<PathBuf> {
    let home = env::home_dir()?;
    let named = || {
        let known = fs::read_to_string(home.join(".config/user-dirs.dirs")).ok()?;
        let line = known.lines().find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
        let path = line.trim_matches('"');
        Some(path.strip_prefix("$HOME/").map_or_else(|| PathBuf::from(path), |path| home.join(path)))
    };
    let named = if cfg!(target_os = "linux") { named() } else { None };
    Some(named.filter(|folder| folder.is_absolute()).unwrap_or_else(|| home.join("Downloads")))
}

/// All of a file that stays in memory, up to a size.
struct Memory(Vec<u8>, usize);

impl Write for Memory {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        if self.0.len() + piece.len() > self.1 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.write(piece)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A saved file in memory.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut memory = Memory(Vec::new(), HEAVIEST);
    io::copy(&mut fs::File::open(path)?, &mut memory)?;
    Ok(memory.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, net::TcpListener, thread};

    #[test]
    fn a_name_leads_nowhere_else() {
        for (given, name) in [
            ("a.txt", "a.txt"),
            ("../../a.txt", "a.txt"),
            ("C:\\x\\b?.md", "b_.md"),
            ("..", "file"),
            ("", "file"),
            ("bikes\u{202e}fdp.exe", "bikes_fdp.exe"),
            ("a\u{2067}b.txt. ", "a_b.txt"),
            ("CON.txt", "_CON.txt"),
            ("lpt1", "_lpt1"),
            ("com10.txt", "com10.txt"),
        ] {
            assert_eq!(named(given), name);
        }
        let long = named(&format!("{}.png", "vélo ".repeat(100)));
        assert!(long.len() <= LONGEST && long.starts_with("vélo vélo") && long.ends_with(".png"), "{long}");
        assert_eq!(named(&"é".repeat(200)).len(), LONGEST);
    }

    /// The names in a folder, in order.
    fn names(folder: &Path) -> Vec<String> {
        let all = fs::read_dir(folder).unwrap().map(|one| one.unwrap().file_name().into_string().unwrap());
        let mut all: Vec<_> = all.collect();
        all.sort();
        all
    }

    #[test]
    fn a_file_has_its_name_once_all_of_it_is_there() {
        let folder = env::temp_dir().join(format!("boite-app-save-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.txt"), "before").unwrap();
        let path = save_in(&folder, "a.txt", |file| {
            assert_eq!(names(&folder), ["a.txt", "a.txt.part"]);
            file.write_all(b"eleven")
        });
        let path = path.unwrap();
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!((path.file_name().unwrap().to_str().unwrap(), read("a (1).txt")), ("a (1).txt", "eleven".into()));
        if cfg!(windows) {
            assert!(read("a (1).txt:Zone.Identifier").contains("ZoneId=3"));
        }
        #[cfg(target_os = "macos")]
        {
            let mut asks = std::process::Command::new("/usr/bin/xattr");
            let told = asks.args(["-p", "com.apple.quarantine"]).arg(&path).output().unwrap().stdout;
            assert!(told.starts_with(b"0081;"), "{told:?}");
        }
        let cut = save_in(&folder, "b.txt", |file| {
            file.write_all(b"ele")?;
            Err(io::ErrorKind::UnexpectedEof.into())
        });
        assert!(cut.is_err());
        assert_eq!((names(&folder), read("a.txt")), (vec!["a (1).txt".into(), "a.txt".into()], "before".into()));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let folder = env::temp_dir().join(format!("boite-app-free-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let names = [0, 1, 2].map(|_| free(&folder, "a.b.txt").unwrap().0.file_name().unwrap().to_owned());
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(names, ["a.b.txt", "a.b (1).txt", "a.b (2).txt"]);
    }

    #[test]
    fn a_file_that_is_cut_short_is_no_file() {
        const ANSWERS: [&str; 3] =
            ["200 OK\r\nContent-Length: 4\r\n\r\nabcd", "200 OK\r\nContent-Length: 9\r\n\r\nabcd", "404 Gone\r\n\r\n"];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let core = listener.local_addr().unwrap().to_string();
        let served = thread::spawn(move || {
            for answer in ANSWERS {
                let mut stream = listener.accept().unwrap().0;
                let mut asked = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while asked.read_line(&mut line).unwrap() > 2 {}
                write!(stream, "HTTP/1.0 {answer}").unwrap();
            }
        });
        let said = Cell::new(0);
        let get = || {
            let mut to = Vec::new();
            fetch(&core, "/file/x", &mut to, &|came| said.set(came)).map(|()| to).ok()
        };
        assert_eq!([get(), get(), get()], [Some(b"abcd".to_vec()), None, None]);
        served.join().unwrap();
    }
}
