//! A film of a conversation, played where it stands: fetched into a file once it is in sight, read by what the system
//! has for films, and heard as a sound is.

mod clock;
#[cfg(not(target_arch = "wasm32"))]
mod laid;
#[cfg_attr(target_arch = "wasm32", path = "../browser/film.rs")]
pub(super) mod plays;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod reads;
#[cfg(not(target_arch = "wasm32"))]
pub mod reel;
#[cfg_attr(target_arch = "wasm32", path = "../browser/shelf.rs")]
mod shelf;
mod show;

pub use show::{inline, large};

use super::{
    Source, Which,
    sound::{Heard, Player, loud},
};
use crate::{app::Order, pictures, tasks, texts::Text};
use clock::Clock;
use egui::{Context, Id, TextureHandle, TextureOptions, Vec2, mutex::Mutex, vec2};
use plays::Plays;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use web_time::{Duration, Instant};

pub const UNREAD: Text = Text(
    "This computer cannot play this video here. Open it in another app.",
    "Cet ordinateur ne lit pas cette vidéo ici. Ouvrez-la dans une autre app.",
);
/// One that weighs more waits for the person to ask for it.
const LIGHT: u64 = 32 << 20;
/// So many frames after it was last drawn, one that stands is closed.
const KEPT: u64 = 120;
/// The longer sides that pictures are read at.
const SIDES: [u32; 5] = [640, 1280, 1920, 2560, 3840];
/// Behind by more than this, it goes to where it is to be and leaves out what is between.
const LATE: f64 = 1.0;
/// It does so once in this time at the most: each time it reads from a whole picture on.
const AGAIN: Duration = Duration::from_secs(2);

/// A film as it says itself, once it is opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    /// As it is seen: turned, and with square points.
    pub size: [u32; 2],
    pub seconds: f64,
}

/// What is wanted of one, besides what its own buttons do.
#[derive(Clone, Debug)]
pub enum Wish {
    /// Has its bytes here.
    Fetch,
    /// Lays its message out again, now that more is known of it.
    Lay,
    /// Shows it over all of the window.
    Look(Arc<Told>),
}

/// What its message says of it.
#[derive(Debug)]
pub struct Told {
    pub of: Which,
    pub name: String,
    pub bytes: Option<u64>,
    /// Whether how large it is was known as it was laid out.
    pub is_known: bool,
}

/// Where its bytes are.
#[derive(Default)]
enum Stands {
    #[default]
    Away,
    Asked,
    /// So many of them came.
    Coming(u64),
    There(PathBuf),
    Failed(String),
}

#[derive(Default)]
struct Film {
    stands: Stands,
    plays: Option<Plays>,
    texture: Option<TextureHandle>,
    clock: Clock,
    /// The person wants it to go on.
    is_on: bool,
    /// The person holds its line: it waits where they are.
    is_held: bool,
    sound: Option<Player>,
    /// Its sound ended, or no speaker answers: it goes on by itself.
    is_deaf: bool,
    /// There is no sound in it that can be read.
    is_silent: bool,
    side: u32,
    /// Where it was when its bytes went away.
    lost: Option<f64>,
    /// When it left something out last.
    skipped: Option<Instant>,
    /// When it was last drawn, and last drawn over all of the window.
    seen: u64,
    large: u64,
    /// Its message was asked to be laid out again.
    is_told: bool,
}

/// The films of the conversation in view, and what is known of all those that were open.
#[derive(Default)]
struct Films {
    films: HashMap<Which, Film>,
    known: HashMap<Which, Result<Head, String>>,
    /// Those of a private conversation that was left while they came: their files go as soon as they are there.
    unkept: HashSet<Which>,
}

fn shared(ctx: &Context) -> Arc<Mutex<Films>> {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Arc<Mutex<Films>>>(Id::unique("the films")).clone())
}

/// How large one is and how long, or why it cannot be read here, once it was open.
pub fn known(ctx: &Context, of: Which) -> Option<Result<Head, String>> {
    shared(ctx).lock().known.get(&of).cloned()
}

/// The size of one, once it was open.
pub fn size(ctx: &Context, of: Which) -> Option<Vec2> {
    known(ctx, of)?.ok().map(|head| vec2(head.size[0] as f32, head.size[1] as f32))
}

/// The one that came before, in the files of the window whose data folder this is.
pub fn there(data: &Path, of: Which, kind: &str) -> Option<PathBuf> {
    shelf::there(&shelf::folder(data), of, kind)
}

/// Has one of the core where it is read from.
pub async fn brought(
    data: &Path,
    of: (Which, &str),
    (core, source): (&str, &Source),
    told: &dyn Fn(u64),
) -> io::Result<PathBuf> {
    shelf::brought(&shelf::folder(data), of, (core, source), told).await
}

/// Has one be on its way, as when it is seen.
#[cfg(test)]
pub fn asked(ctx: &Context, of: Which) {
    let film = Film { stands: Stands::Asked, ..Film::default() };
    shared(ctx).lock().films.insert(of, film);
}

/// Says that so much of one came.
pub fn comes(ctx: &Context, of: Which, came: u64) {
    if let Some(film) = shared(ctx).lock().films.get_mut(&of) {
        film.stands = Stands::Coming(came);
        ctx.request_repaint();
    }
}

/// Says where one is, or why it did not come.
pub fn came(ctx: &Context, of: Which, path: Result<PathBuf, String>) {
    let films = shared(ctx);
    let mut films = films.lock();
    let is_unkept = films.unkept.remove(&of);
    if let Some(film) = films.films.get_mut(&of) {
        film.stands = path.map_or_else(Stands::Failed, Stands::There);
        ctx.request_repaint();
    } else if let Some(path) = path.ok().filter(|_| is_unkept) {
        lets_go(vec![path]);
    }
}

/// Has one wait where it is.
pub fn pause(ctx: &Context, of: Which) {
    if let Some(film) = shared(ctx).lock().films.get_mut(&of) {
        film.stop(Instant::now());
    }
}

/// The same once what covered the window is gone, unless it is in sight behind it.
pub fn uncovered(ctx: &Context, of: Which) {
    let now = ctx.cumulative_pass_nr();
    if let Some(film) = shared(ctx).lock().films.get_mut(&of)
        && film.seen + 2 < now
    {
        film.stop(Instant::now());
    }
}

/// What a key does with one that is large.
pub enum Key {
    Turn,
    Quiet,
    /// So many seconds on, or back.
    By(f64),
}

pub fn key(ctx: &Context, of: Which, key: &Key, orders: &mut Vec<Order>) {
    let films = shared(ctx);
    let mut films = films.lock();
    let Some(film) = films.films.get_mut(&of) else { return };
    let now = Instant::now();
    match key {
        Key::Turn => film.turn(now),
        Key::By(by) => film.to(film.clock.now(now) + by, now),
        Key::Quiet => loud::turn(ctx, orders),
    }
    ctx.request_repaint();
}

/// Closes those that nothing drew for a while, unless they are heard.
pub fn sweep(ctx: &Context) {
    let (pass, now) = (ctx.cumulative_pass_nr(), Instant::now());
    let films = shared(ctx);
    for film in films.lock().films.values_mut() {
        if film.plays.is_some() && film.seen.max(film.large) + KEPT < pass && !(film.is_on && !film.clock.is_over(now))
        {
            film.stop(now);
            (film.plays, film.texture) = (None, None);
        }
    }
}

/// Closes them all: their conversation is left. One that was private leaves no file.
pub fn leave(ctx: &Context, private: Option<&Path>) {
    let films = shared(ctx);
    let mut films = films.lock();
    let left = std::mem::take(&mut films.films);
    shelf::leave();
    let Some(folder) = private.map(shelf::folder) else { return };
    let mut paths = Vec::new();
    for (of, film) in left {
        match film.stands {
            Stands::There(path) if path.starts_with(&folder) => paths.push(path),
            Stands::Asked | Stands::Coming(_) => drop(films.unkept.insert(of)),
            _ => {}
        }
    }
    lets_go(paths);
}

/// Removes these files. The thread that reads one may hold it for a moment more, and some systems then keep it.
fn lets_go(mut paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let _ = tasks::apart("films", move || {
        for _ in 0..20 {
            paths.retain(|path| std::fs::remove_file(path).is_err() && path.exists());
            if paths.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
}

impl Film {
    fn stop(&mut self, now: Instant) {
        self.clock.stop(now);
        (self.is_on, self.sound) = (false, None);
    }

    fn turn(&mut self, now: Instant) {
        if self.is_on {
            return self.stop(now);
        }
        if self.clock.is_over(now) {
            self.to(0.0, now);
        }
        (self.is_on, self.is_deaf) = (true, false);
    }

    fn to(&mut self, second: f64, now: Instant) {
        self.clock.to(second, now);
        // The sound begins again from there.
        (self.sound, self.is_deaf) = (None, false);
        if let Some(plays) = &mut self.plays {
            plays.to(self.clock.now(now));
        }
    }

    /// Opens it once its bytes are here, and has what shows be that of now. Returns when there is something else to
    /// show.
    fn step(
        &mut self,
        ctx: &Context,
        of: Which,
        side: u32,
        known: &mut HashMap<Which, Result<Head, String>>,
    ) -> Option<Duration> {
        let Stands::There(path) = &self.stands else { return None };
        let now = Instant::now();
        let side = SIDES.into_iter().find(|one| *one >= side).unwrap_or(SIDES[SIDES.len() - 1]);
        let second = self.clock.now(now);
        let plays = match &mut self.plays {
            Some(plays) => plays,
            none => {
                self.side = side;
                none.insert(Plays::new(ctx, path.clone(), side, second))
            }
        };
        if self.lost != Some(second) && plays.is_lost() {
            // Its address was good for a while. It is asked for again, and goes on from there.
            self.stop(now);
            (self.plays, self.stands, self.lost) = (None, Stands::Away, Some(second));
            return None;
        }
        if let Some(why) = plays.why() {
            known.insert(of, Err(why));
            self.stop(now);
            return None;
        }
        let head = plays.head()?;
        self.clock.lasts = self.clock.lasts.max(head.seconds);
        known.insert(of, Ok(head));
        if side > self.side {
            // What is shown larger is read again, unless all of it was read.
            if head.size.into_iter().max().unwrap_or_default() > self.side {
                plays.side(side, second);
            }
            self.side = side;
        }
        let mut begins = false;
        if self.is_on && !self.is_held {
            if self.sound.is_none() && !self.is_deaf && !self.is_silent {
                self.sound = Some(Player::film(ctx, of, path.clone(), second));
            }
            match self.sound.as_ref().map(Player::heard) {
                Some(Heard::Here(Some(second))) => self.clock.follow(second, now),
                Some(Heard::Here(None)) => {
                    self.clock.stop(now);
                    begins = true;
                }
                Some(Heard::Other) => return self.stop_with(now),
                Some(Heard::Over { is_none }) => {
                    (self.sound, self.is_deaf) = (None, true);
                    self.is_silent |= is_none;
                    self.clock.go(now);
                }
                None => self.clock.go(now),
            }
        } else {
            self.clock.stop(now);
            self.sound = None;
        }
        let second = self.clock.now(now);
        let plays = self.plays.as_mut()?;
        let due = plays.due(second);
        if let Some(image) = due.image {
            match &mut self.texture {
                Some(texture) => pictures::over(texture, image),
                none => *none = Some(ctx.load_texture("film", image, TextureOptions::LINEAR)),
            }
        }
        if due.late > LATE && self.skipped.is_none_or(|since| since.elapsed() > AGAIN) {
            self.skipped = Some(now);
            plays.to(second);
        }
        if due.is_over && self.clock.lasts == 0.0 {
            // It did not say how long it is.
            self.clock.lasts = second.max(0.1);
        }
        if !self.is_on || self.is_held {
            return None;
        }
        if self.clock.is_over(now) {
            self.stop(now);
            return None;
        }
        let to_end = (self.clock.lasts > 0.0).then_some(self.clock.lasts);
        let next = due.next.or(to_end.filter(|_| due.is_over)).map(|at| at - second);
        // The sound says that it begins by nothing but being there.
        let next = if begins { Some(next.unwrap_or(1.0).min(0.02)) } else { next };
        next.map(|by| Duration::from_secs_f64(by.clamp(0.001, 1.0)))
    }

    fn stop_with(&mut self, now: Instant) -> Option<Duration> {
        self.stop(now);
        None
    }
}
