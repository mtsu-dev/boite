//! A file of a conversation on its way to this machine: the core gives its address, and it is fetched there into the
//! downloads of the person, or into memory to be heard.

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
}

impl Want {
    /// Where a sound begins.
    pub const fn second(self) -> f64 {
        if let Self::From(second) = self { second } else { 0.0 }
    }

    const fn heard(self) -> bool {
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
    let fill = |to: &mut dyn Write| match source {
        Source::Address(address) | Source::Page(address) => fetch(core, address, to, told),
        Source::Whole(data) => {
            let data = data.rsplit(',').next().unwrap_or_default();
            to.write_all(&BASE64_STANDARD.decode(data).map_err(io::Error::other)?)
        }
    };
    if want.heard() {
        let mut memory = Memory(Vec::new(), HEAVIEST);
        fill(&mut memory)?;
        return Ok(Step::Sound(memory.0));
    }
    save(name, |file| fill(file)).map(Step::There)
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

/// Puts a file among the downloads under its name, or under one like it when that is taken.
fn save(name: &str, fill: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<PathBuf> {
    let folder = downloads().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(&folder)?;
    let (path, mut file) = free(&folder, &named(name))?;
    match fill(&mut file) {
        Ok(()) => Ok(path),
        Err(error) => {
            drop(file);
            let _ = fs::remove_file(&path);
            Err(error)
        }
    }
}

/// A name that every system takes, and that leads to no other folder.
fn named(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let sign = |sign: char| if sign.is_control() || "<>:\"|?*".contains(sign) { '_' } else { sign };
    let name: String = last.chars().map(sign).collect();
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { "file".into() } else { name.into() }
}

fn free(folder: &Path, name: &str) -> io::Result<(PathBuf, fs::File)> {
    let (stem, ending) = name.rsplit_once('.').map_or((name, String::new()), |(stem, end)| (stem, format!(".{end}")));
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
        for (given, name) in
            [("a.txt", "a.txt"), ("../../a.txt", "a.txt"), ("C:\\x\\b?.md", "b_.md"), ("..", "file"), ("", "file")]
        {
            assert_eq!(named(given), name);
        }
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
