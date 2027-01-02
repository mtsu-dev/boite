//! How a film is made: scrcpy runs on the device, and calls back here with the pictures.

use super::{Film, scrcpy, sdk};
use crate::{
    App,
    attachments::in_background,
    error::{Error, log},
    token, words,
};
use anyhow::{Context, bail, ensure};
use api::mobiles::{Platform, Size};
use host::task::Task;
use scrcpy::{Piece, opening, piece, said};
use sdk::{LIMIT, Ran, run};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncWriteExt as _, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::timeout,
};

/// How long the device has to connect, and to take what it is sent.
const CONNECTED: Duration = Duration::from_secs(15);
const PUSHED: Duration = Duration::from_secs(60);
const FOREVER: Duration = Duration::MAX;
/// How long what ends has to say why.
const A_MOMENT: Duration = Duration::from_secs(1);

/// The tool, for one device.
struct Adb<'a> {
    path: PathBuf,
    serial: &'a str,
}

impl Adb<'_> {
    async fn ask(&self, words: &[&str], limit: Duration) -> Ran {
        run(&self.path, &[&["-s", self.serial][..], words].concat(), limit).await
    }
}

/// What a film leaves behind.
#[derive(Default)]
struct Left {
    /// What `adb` still leads to this machine.
    socket: Option<String>,
    server: Option<Task<Ran>>,
}

impl Film {
    /// Makes the film, until somebody ends it or nobody watches.
    pub async fn keep(self: Arc<Self>, app: &'static App, serial: String, told: mpsc::UnboundedReceiver<Vec<u8>>) {
        let (mut left, mut reel) = (Left::default(), self.roll.reel.subscribe());
        let why = tokio::select! {
            () = async { drop(reel.wait_for(|reel| reel.end.is_some()).await) } => None,
            () = self.roll.asked.forgotten() => None,
            ended = self.make(app, &serial, told, &mut left) => {
                let why = ended.unwrap_or_else(|error| format!("{error:#}"));
                log!("the live stream of {} failed: {why}", self.name);
                Some(words::start(&why, 600))
            }
        };
        self.end(why);
        left.tidy(&serial).await;
    }

    /// Gives why it ended.
    async fn make(
        &self,
        app: &'static App,
        serial: &str,
        told: mpsc::UnboundedReceiver<Vec<u8>>,
        left: &mut Left,
    ) -> anyhow::Result<String> {
        let started = Instant::now();
        let adb = Adb { path: sdk::driver(Platform::Android).map_err(Error::into_anyhow)?, serial };
        // Eight digits, of which scrcpy wants the first to be under 8: no letter of ours is over 127.
        let id = token::hex(api::random::<4>(""));
        self.prepare(app, &adb, &id).await?;
        let (film, control, server) = self.connect(&adb, &id, left).await?;
        log!(Info, "the live stream of {} connected in {:?}", self.name, started.elapsed());
        self.is_connected.store(true, Relaxed);
        let lost = tokio::select! {
            lost = self.watch(film) => lost,
            lost = self.talk(control, told) => lost,
            ran = &mut *server => return Ok(ended(&ran?)),
        };
        self.is_connected.store(false, Relaxed);
        // The connection of a device that was unplugged ends before `adb` says so.
        if let Ok(ran) = timeout(A_MOMENT, server).await {
            return Ok(ended(&ran?));
        }
        let is_over = |error: &std::io::Error| error.kind() == ErrorKind::UnexpectedEof;
        Ok(match lost {
            Err(error) if !error.downcast_ref().is_some_and(is_over) => format!("{error:#}"),
            _ => format!("{} stopped streaming", self.name),
        })
    }

    /// Gives scrcpy to the device, and finds how large its screen is.
    async fn prepare(&self, app: &'static App, adb: &Adb<'_>, id: &str) -> anyhow::Result<()> {
        // scrcpy removes its own file from the device once it runs.
        let (place, id) = (app.dir.join("scrcpy"), id.to_string());
        let jar = in_background(move || Ok(jar(&place, &id)?)).await.map_err(Error::into_anyhow)?;
        let pushed = adb.ask(&["push", &jar.to_string_lossy(), scrcpy::PLACE], PUSHED).await;
        ensure!(pushed.ok, "adb push of the scrcpy server failed: {}", pushed.why);
        let size = adb.ask(&["shell", "wm", "size"], LIMIT).await;
        let why = || format!("adb shell wm size gave no screen size: {}", words::start(&size.why, 200));
        let screen = screen(&size.text()).with_context(why)?;
        self.roll.reel.send_modify(|reel| reel.screen = Some(screen));
        Ok(())
    }

    /// Starts scrcpy, which calls back twice: for the film, then for what it is told.
    async fn connect<'a>(
        &self,
        adb: &Adb<'_>,
        id: &str,
        left: &'a mut Left,
    ) -> anyhow::Result<(TcpStream, TcpStream, &'a mut Task<Ran>)> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = format!("tcp:{}", listener.local_addr()?.port());
        let socket = left.socket.insert(scrcpy::socket(id)).clone();
        let reversed = adb.ask(&["reverse", &socket, &port], LIMIT).await;
        ensure!(reversed.ok, "adb reverse failed: {}", reversed.why);
        let bits = match self.side {
            ..=720 => 1_500_000,
            721..=1280 => 3_000_000,
            _ => 5_000_000,
        };
        let words = [vec!["-s".into(), adb.serial.into()], scrcpy::start(id, self.side, bits)].concat();
        let path = adb.path.clone();
        // It runs for as long as the film does.
        let runs = async move { run(&path, &words.iter().map(String::as_str).collect::<Vec<_>>(), FOREVER).await };
        let server = left.server.insert(host::task::spawn(runs));
        let both = async { std::io::Result::Ok((listener.accept().await?.0, listener.accept().await?.0)) };
        let (film, control) = tokio::select! {
            both = timeout(CONNECTED, both) => {
                both.with_context(|| format!("{} did not connect its video within 15 seconds", self.name))??
            }
            ran = &mut *server => bail!(ended(&ran?)),
        };
        left.socket = None;
        close(adb.path.clone(), adb.serial.into(), socket);
        control.set_nodelay(true)?;
        Ok((film, control, server))
    }

    async fn watch(&self, film: TcpStream) -> anyhow::Result<()> {
        let mut film = BufReader::new(film);
        opening(&mut film).await?;
        let mut setup = vec![];
        loop {
            match piece(&mut film).await? {
                Piece::Begin(size) => self.roll.reel.send_modify(|reel| {
                    reel.screen = reel.screen.map(|screen| held(screen, size));
                    reel.begin(size, None);
                }),
                Piece::Setup(bytes) => setup = bytes,
                // A player may begin with any whole picture.
                Piece::Picture { is_whole: true, at, bytes } => {
                    let bytes = [&setup[..], &bytes].concat();
                    self.roll.reel.send_modify(|reel| reel.add(true, at, &bytes));
                }
                Piece::Picture { at, bytes, .. } => self.roll.reel.send_modify(|reel| reel.add(false, at, &bytes)),
            }
        }
    }

    /// Tells the device what it is told, and hears what it answers.
    async fn talk(&self, control: TcpStream, mut told: mpsc::UnboundedReceiver<Vec<u8>>) -> anyhow::Result<()> {
        let (hears, mut tells) = control.into_split();
        let mut hears = BufReader::new(hears);
        let hear = async {
            loop {
                self.hear(said(&mut hears).await?);
            }
        };
        let tell = async {
            while let Some(message) = told.recv().await {
                tells.write_all(&message).await?;
            }
            Ok(())
        };
        tokio::select! {
            lost = hear => lost,
            lost = tell => lost,
        }
    }
}

impl Left {
    /// scrcpy ends by itself once its connections are closed, and puts the device back as it was.
    async fn tidy(self, serial: &str) {
        if let (Some(socket), Ok(adb)) = (self.socket, sdk::driver(Platform::Android)) {
            close(adb, serial.into(), socket);
        }
        if let Some(mut server) = self.server.filter(|server| !server.is_finished())
            && timeout(A_MOMENT, &mut server).await.is_err()
        {
            server.abort();
        }
    }
}

fn close(adb: PathBuf, serial: String, socket: String) {
    host::task::spawn(async move { run(&adb, &["-s", &serial, "reverse", "--remove", &socket], LIMIT).await });
}

fn ended(ran: &Ran) -> String {
    let said: Vec<_> = ran.why.lines().rev().take(3).collect();
    let said = said.into_iter().rev().collect::<Vec<_>>().join(" ");
    let code = ran.code.map_or("ended".into(), |code| format!("exited with code {code}"));
    format!("the scrcpy server {code}{}{said}", if said.is_empty() { "" } else { ": " })
}

/// What runs on the device, where `adb` can read it.
fn jar(place: &Path, id: &str) -> std::io::Result<PathBuf> {
    let path = place.join(scrcpy::NAME);
    if !fs::read(&path).is_ok_and(|bytes| bytes == scrcpy::JAR) {
        fs::create_dir_all(place)?;
        let part = place.join(id);
        fs::write(&part, scrcpy::JAR)?;
        fs::rename(part, &path)?;
    }
    Ok(path)
}

/// The screen the way the device is held, which its film shows.
fn held(screen: Size, film: Size) -> Size {
    let is_wide = |size: Size| size.width > size.height;
    if is_wide(screen) == is_wide(film) { screen } else { Size { width: screen.height, height: screen.width } }
}

/// What `wm size` says. A size that somebody chose is the one the screen has.
fn screen(said: &str) -> Option<Size> {
    let size = |kind: &str| {
        let (_, size) = said.split_once(kind)?;
        let (width, height) = size.split_whitespace().next()?.split_once('x')?;
        Some(Size { width: width.parse().ok()?, height: height.parse().ok()? })
    };
    size("Override size:").or_else(|| size("Physical size:"))
}

#[cfg(test)]
mod tests {
    use super::{Size, held, screen};

    #[test]
    fn a_film_shows_the_screen_the_way_it_is_held() {
        let (tall, wide) = (Size { width: 1080, height: 2400 }, Size { width: 2400, height: 1080 });
        let film = Size { width: 1280, height: 576 };
        assert_eq!((held(tall, film), held(wide, film)), (wide, wide));
    }

    #[test]
    fn a_size_that_was_chosen_is_the_one_of_the_screen() {
        assert_eq!(
            screen("Physical size: 1080x2400\nOverride size: 720x1600\n"),
            Some(Size { width: 720, height: 1600 })
        );
        assert_eq!(screen("Physical size: 1080x2400\r\n"), Some(Size { width: 1080, height: 2400 }));
        assert_eq!(screen("error: no devices"), None);
    }
}
