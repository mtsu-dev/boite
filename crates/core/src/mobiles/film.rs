//! The screen of an Android device as a film, which scrcpy makes on the device. All who watch one device share it. It
//! starts with the first of them, and ends a few seconds after the last one asked for more.

mod making;
mod reel;

use super::{All, Device, Target, films, ready, scrcpy, sdk};
use crate::{
    App,
    error::{Result, refuse},
    router::Ctx,
};
use api::{
    ThreadId,
    mobiles::{
        self, Act, After, ClipboardParams, Copied, Copy, MobileId, Platform, Playing, Point, SIZES, StreamParams, Touch,
    },
};
use parking_lot::Mutex;
use reel::{End, Reel, held};
use scrcpy::{COPIED, Said, Spot, copied, copy, key, scroll, text, touch};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{sleep, timeout},
};

/// The longest sides that are filmed. Between two of them, a client gets the larger.
const FILMED: [u32; 7] = [480, 720, 1024, 1280, 1600, 1920, 2560];
const USUAL: u32 = 1280;
/// How long a request waits for something new, and for a film to start.
const NEWS: Duration = Duration::from_secs(1);
const OPENING: Duration = Duration::from_secs(3);
/// How long it has to answer.
const REPLY: Duration = Duration::from_secs(3);
/// How long a failure is told before the next request tries again.
const SULKS: Duration = Duration::from_secs(15);
/// Between two places of a finger that moves.
const STEP: Duration = Duration::from_millis(16);

pub struct Film {
    name: String,
    /// The longest side.
    side: u32,
    reel: watch::Sender<Reel>,
    /// What scrcpy is told.
    tells: mpsc::UnboundedSender<Vec<u8>>,
    waits: Mutex<Waits>,
    /// Until when somebody waits for more, or did.
    asked: Mutex<Instant>,
}

/// Who waits for the device to answer.
#[derive(Default)]
struct Waits {
    clipboards: Vec<oneshot::Sender<String>>,
    taken: HashMap<u64, oneshot::Sender<()>>,
    number: u64,
}

/// Whether `adb` can type it: what a keyboard of the United States has.
pub fn is_plain(text: &str) -> bool {
    text.bytes().all(|byte| (b' '..=b'~').contains(&byte))
}

pub async fn play(ctx: Ctx, asked: StreamParams) -> Result<mobiles::Film> {
    let side = asked.max_size.unwrap_or(USUAL);
    if !SIZES.contains(&side) {
        refuse!("device stream maxSize must be an integer from {} to {}", SIZES.start(), SIZES.end());
    }
    let side = FILMED.into_iter().find(|filmed| *filmed >= side).unwrap_or(USUAL);
    let target = ready(ctx, asked.thread_id, &asked.device_id)?;
    let told = |state, reason: Option<String>| {
        Ok(mobiles::Film { device_id: asked.device_id.clone(), state, reason, picture: None, chunks: vec![] })
    };
    if let Err(why) = films(ctx.app)? {
        return told(Playing::Off, Some(why));
    }
    if target.mobile.platform == Platform::Ios {
        let why = "iOS Simulators have no live stream; the panel shows their screenshots";
        return told(Playing::Unavailable, Some(why.into()));
    }
    let mut film = current(ctx.app, asked.thread_id, &target, side)?;
    loop {
        film.wait(asked.after.as_ref()).await;
        let reel = film.reel.borrow();
        let Some(end) = &reel.end else {
            let Some(picture) = reel.picture() else { return told(Playing::Starting, None) };
            let news = reel.news(asked.after.as_ref()).cloned().collect();
            let film = told(Playing::Live, None)?;
            return Ok(mobiles::Film { picture: Some(picture), chunks: news, ..film });
        };
        if let Some(why) = &end.why {
            return told(Playing::Failed, Some(why.clone()));
        }
        // A larger one may have taken its place.
        let next = ctx.app.mobiles.all.lock().known.get(&asked.device_id).and_then(|device| device.film.clone());
        let Some(next) = next.filter(|next| !Arc::ptr_eq(next, &film)) else {
            return told(Playing::Off, Some("the live stream stopped".into()));
        };
        drop(reel);
        film = next;
    }
}

/// The film of a device, which starts unless it plays already or just failed. A larger screen has it start again.
fn current(app: &'static App, thread: ThreadId, target: &Target, side: u32) -> Result<Arc<Film>> {
    let mut all = app.mobiles.all.lock();
    let id = &target.mobile.id;
    let is_shown = all.shows(thread, id);
    let All { known, .. } = &mut *all;
    let Some(device) = known.get_mut(id).filter(|_| is_shown) else {
        refuse!(
            { "says": "device-closed", "id": id, "deviceId": id },
            "{id} is not open in this conversation; open it first"
        );
    };
    if let Some(film) = &device.film {
        let reel = film.reel.borrow();
        let stays = match &reel.end {
            Some(end) => end.why.is_some() && end.at.elapsed() < SULKS,
            None => side <= film.side || reel.picture().is_none(),
        };
        if stays {
            return Ok(film.clone());
        }
    }
    device.stop_film();
    let (tells, told) = mpsc::unbounded_channel();
    let film = Arc::new(Film {
        name: target.mobile.name.clone(),
        side,
        reel: watch::Sender::default(),
        tells,
        waits: Mutex::default(),
        asked: Mutex::new(Instant::now()),
    });
    device.film = Some(film.clone());
    host::task::spawn(film.clone().keep(app, target.serial.clone(), told));
    Ok(film)
}

/// The film that a device can be touched through.
pub fn playing(app: &App, id: &MobileId) -> Option<Arc<Film>> {
    let film = app.mobiles.all.lock().known.get(id).and_then(|Device { film, .. }| film.clone())?;
    film.spot(Point { x: 0, y: 0 }).is_ok().then_some(film)
}

pub async fn clipboard(ctx: Ctx, asked: ClipboardParams) -> Result<Copied> {
    let id = asked.device_id;
    if ready(ctx, asked.thread_id, &id)?.mobile.platform == Platform::Ios {
        let why = "iOS Simulators have no live stream";
        refuse!({ "deviceId": id }, "the device clipboard needs an Android device: {why}");
    }
    let Some(film) = playing(ctx.app, &id) else {
        let how = films(ctx.app)?.err().unwrap_or_else(|| "show the device in the Device panel to start it".into());
        refuse!({ "deviceId": id }, "the device clipboard needs the live stream: {how}");
    };
    Ok(Copied { text: film.clipboard(asked.copy).await? })
}

impl Film {
    pub fn stop(&self) {
        self.end(None);
    }

    /// Only the first end counts.
    fn end(&self, why: Option<String>) {
        self.reel.send_if_modified(|reel| {
            let is_first = reel.end.is_none();
            if is_first {
                reel.end = Some(End { at: Instant::now(), why });
            }
            is_first
        });
        // Nobody answers those who wait.
        *self.waits.lock() = Waits::default();
    }

    /// Waits for something that is not told yet.
    async fn wait(&self, after: Option<&After>) {
        let mut reel = self.reel.subscribe();
        let is_playing = reel.borrow().picture().is_some();
        let is_new = |reel: &Reel| match after {
            _ if reel.end.is_some() => true,
            Some(after) if is_playing => after.id != reel.id || reel.news(Some(after)).next().is_some(),
            _ => reel.picture().is_some(),
        };
        let limit = if is_playing { NEWS } else { OPENING };
        {
            let mut asked = self.asked.lock();
            *asked = (*asked).max(Instant::now() + limit);
        }
        drop(timeout(limit, async { drop(reel.wait_for(is_new).await) }).await);
    }

    fn hear(&self, said: Said) {
        let mut waits = self.waits.lock();
        match said {
            Said::Clipboard(text) => {
                waits.clipboards.retain(|asks| !asks.is_closed());
                if !waits.clipboards.is_empty() {
                    let _ = waits.clipboards.remove(0).send(text);
                }
            }
            Said::Took(number) => {
                if let Some(waits) = waits.taken.remove(&number) {
                    let _ = waits.send(());
                }
            }
        }
    }

    fn tell(&self, message: Vec<u8>) -> Result<()> {
        if self.reel.borrow().end.is_some() || self.tells.send(message).is_err() {
            refuse!("the live stream of {} ended", self.name);
        }
        Ok(())
    }

    /// From a pixel of the screen to one of the film.
    fn spot(&self, at: Point) -> Result<Spot> {
        let reel = self.reel.borrow();
        let (true, None, Some(size), Some(screen)) = (reel.is_connected, &reel.end, reel.size, reel.screen) else {
            refuse!("the live stream of this device is not running");
        };
        let screen = held(screen, size);
        let scaled = |at: u32, screen: u32, film: u32| {
            let at = f64::from(at) * f64::from(film) / f64::from(screen.max(1));
            (at.round() as u32).min(film.saturating_sub(1))
        };
        Ok(Spot { x: scaled(at.x, screen.width, size.width), y: scaled(at.y, screen.height, size.height), of: size })
    }

    pub async fn act(&self, act: &Act) -> Result<()> {
        match act {
            Act::Tap(at) => {
                let at = self.spot(*at)?;
                self.tell([touch(Touch::Down, 0, at), touch(Touch::Up, 0, at)].concat())
            }
            Act::Swipe { from, to, duration_ms } => {
                let lasts = Duration::from_millis(duration_ms.unwrap_or(300).into());
                let steps = (lasts.as_millis() / STEP.as_millis()).max(2) as u32;
                self.tell(touch(Touch::Down, 0, self.spot(*from)?))?;
                for step in 1..=steps {
                    sleep(lasts / steps).await;
                    let way = f64::from(step) / f64::from(steps);
                    let on = |from: u32, to: u32| (f64::from(from) * (1.0 - way) + f64::from(to) * way).round() as u32;
                    let at = Point { x: on(from.x, to.x), y: on(from.y, to.y) };
                    let action = if step == steps { Touch::Up } else { Touch::Move };
                    self.tell(touch(action, 0, self.spot(at)?))?;
                }
                Ok(())
            }
            Act::Touch { action, at, pointer_id } => {
                self.tell(touch(*action, pointer_id.unwrap_or_default(), self.spot(*at)?))
            }
            Act::Scroll { at, dx, dy } => self.tell(scroll(self.spot(*at)?, *dx, *dy)),
            Act::Key { key: pressed } => self.tell(key(*pressed)),
            Act::Text { text: typed } if is_plain(typed) => self.tell(text(typed)),
            // It types only what a keyboard has.
            Act::Text { text } => self.copy(text, true).await,
            Act::Clipboard { text, paste } => self.copy(text, *paste == Some(true)).await,
        }
    }

    /// Fills its clipboard, and makes sure that it did.
    async fn copy(&self, text: &str, paste: bool) -> Result<()> {
        if text.len() > COPIED {
            refuse!("device clipboard text must be at most {COPIED} UTF-8 bytes");
        }
        let (takes, taken) = oneshot::channel();
        let number = {
            let mut waits = self.waits.lock();
            waits.number += 1;
            let number = waits.number;
            waits.taken.insert(number, takes);
            number
        };
        self.tell(copy(number, text, paste))?;
        match timeout(REPLY, taken).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => refuse!("the live stream of {} ended before its clipboard was set", self.name),
            Err(_) => {
                self.waits.lock().taken.remove(&number);
                refuse!("{} did not confirm its clipboard", self.name)
            }
        }
    }

    /// Its clipboard, empty when there is no text in it.
    async fn clipboard(&self, first: Option<Copy>) -> Result<String> {
        let (tells, told) = oneshot::channel();
        self.waits.lock().clipboards.push(tells);
        self.tell(copied(first))?;
        Ok(timeout(REPLY, told).await.ok().and_then(Result::ok).unwrap_or_default())
    }
}
