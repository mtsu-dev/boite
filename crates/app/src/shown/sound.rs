//! A sound of a conversation, heard here. A thread reads it from memory and keeps the speakers a moment ahead; what is
//! drawn only looks at where it is.

mod line;
#[cfg(test)]
mod tests;

pub use line::show;

use super::saved::Which;
use crate::texts::Text;
use cpal::{
    Data, ErrorKind, FromSample, SampleFormat, SizedSample, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use egui::{Context, Id, mutex::Mutex};
use std::{
    collections::VecDeque,
    env,
    io::Cursor,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use symphonia::core::{
    codecs::audio::AudioDecoder,
    errors::Error,
    formats::{FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::MediaSourceStream,
    units::Time,
};

pub const HEAR: Text = Text("Play", "Écouter");
const PLACE: Text = Text("Position in {}", "Position dans {}");
const UNREAD: Text = Text(
    "This sound cannot be played here. Open it to hear it in another program.",
    "Impossible de lire ce son ici. Ouvrez-le pour l'écouter dans un autre programme.",
);
const SILENT: Text = Text(
    "No speaker answers. Check the sound of this computer.",
    "Aucune sortie audio ne répond. Vérifiez le son de cet ordinateur.",
);
/// Where a test hears a sound: nowhere, at the pace of time.
const NOWHERE: &str = "BOITE_SPEAKER";
/// How far ahead the speakers are kept, in seconds.
const AHEAD: f64 = 0.4;
const PACE: Duration = Duration::from_millis(60);
/// A way out that goes sooner than this did not work at all.
const BRIEF: Duration = Duration::from_secs(1);
/// The rates of a sound, in samples a second. A file can say any other, down to none.
const RATES: std::ops::RangeInclusive<u32> = 1_000..=1_000_000;

/// Where the one that is heard is.
#[derive(Clone, Copy, Default)]
struct At {
    of: Option<Which>,
    second: f64,
    lasts: f64,
    is_on: bool,
    trouble: Option<Text>,
}

type Shared = Arc<Mutex<At>>;

/// The one sound of the window. It is over when this goes.
pub struct Player {
    pub of: Which,
    asks: Sender<Ask>,
    at: Shared,
}

enum Ask {
    Turn,
    To(f64),
}

fn shared(ctx: &Context) -> Shared {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Shared>(Id::unique("the sound that is heard")).clone())
}

impl Player {
    /// Has it heard from this second on.
    pub fn new(ctx: &Context, of: Which, bytes: Vec<u8>, from: f64) -> Self {
        let (asks, asked) = channel();
        let (at, ctx) = (shared(ctx), ctx.clone());
        let here = at.clone();
        *at.lock() = At { of: Some(of), second: from, is_on: true, ..At::default() };
        thread::spawn(move || {
            let told = whole(|| hear(bytes, from, &asked, &at, &mut Out::open));
            let mut now = at.lock();
            // Another one may have begun.
            if now.of == Some(of) {
                (now.is_on, now.trouble) = (false, told.err());
            }
            drop(now);
            ctx.request_repaint();
        });
        Self { of, asks, at: here }
    }

    /// Whether it still listens: it does not once its sound could not be read, or another one began.
    pub fn turn(&self) -> bool {
        self.asks(Ask::Turn)
    }

    pub fn to(&self, second: f64) -> bool {
        self.asks(Ask::To(second))
    }

    fn asks(&self, ask: Ask) -> bool {
        self.at.lock().of == Some(self.of) && self.asks.send(ask).is_ok()
    }
}

/// What reads a sound may fail on one that is made wrong: the button says so, and does not stay on.
fn whole(hears: impl FnOnce() -> Result<(), Text>) -> Result<(), Text> {
    catch_unwind(AssertUnwindSafe(hears)).unwrap_or(Err(UNREAD))
}

/// What is read of a sound, in two channels.
pub struct Reading {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    lasts: f64,
}

impl Reading {
    pub fn of(bytes: Vec<u8>) -> Option<Self> {
        let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let probe = symphonia::default::get_probe();
        let format = probe.probe(&Hint::new(), source, Default::default(), Default::default()).ok()?;
        let track = format.default_track(TrackType::Audio)?;
        let params = track.codec_params.as_ref()?.audio()?;
        if params.sample_rate.is_some_and(|rate| !RATES.contains(&rate)) {
            return None;
        }
        let decoder = symphonia::default::get_codecs().make_audio_decoder(params, &Default::default()).ok()?;
        let whole = track.time_base.zip(track.duration).and_then(|(base, lasts)| base.calc_duration(lasts));
        let counted = || Some(track.num_frames? as f64 / f64::from(params.sample_rate?));
        let lasts = whole.map(|lasts| lasts.as_secs_f64()).or_else(counted).unwrap_or_default();
        let track = track.id;
        Some(Self { format, decoder, track, lasts })
    }

    /// The next piece with its rate, or nothing at the end.
    pub fn next(&mut self) -> Option<(u32, Vec<[f32; 2]>)> {
        loop {
            let packet = self.format.next_packet().ok()??;
            if packet.track_id != self.track {
                continue;
            }
            let read = match self.decoder.decode(&packet) {
                Ok(read) => read,
                Err(Error::DecodeError(_)) => continue,
                Err(_) => return None,
            };
            let (rate, channels) = (read.spec().rate(), read.spec().channels().count().max(1));
            if !RATES.contains(&rate) {
                return None;
            }
            let mut all = vec![0.0_f32; read.samples_interleaved()];
            read.copy_to_slice_interleaved(&mut all);
            return Some((rate, all.chunks_exact(channels).map(|one| [one[0], one[1.min(channels - 1)]]).collect()));
        }
    }

    fn to(&mut self, second: f64) {
        if let Some(time) = Time::try_from_secs_f64(second.max(0.0)) {
            let _ = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) });
            self.decoder.reset();
        }
    }
}

/// What the speakers take from, at their own rate.
#[derive(Default)]
pub struct Ahead {
    samples: VecDeque<[f32; 2]>,
    taken: u64,
}

/// The way out: a device, or nothing at all for a test.
pub struct Out {
    pub rate: f64,
    pub ahead: Arc<Mutex<Ahead>>,
    stream: Option<Stream>,
    since: Instant,
    opened: Instant,
    /// The device went, or takes nothing any more.
    lost: Arc<AtomicBool>,
}

impl Out {
    pub fn open() -> Option<Self> {
        if env::var_os(NOWHERE).is_some() {
            return Some(Self::nowhere());
        }
        let (ahead, lost) = (Arc::<Mutex<Ahead>>::default(), Arc::<AtomicBool>::default());
        let device = cpal::default_host().default_output_device()?;
        let found = device.default_output_config().ok()?;
        let write = writer(found.sample_format())?;
        let (channels, from) = (usize::from(found.channels()).max(1), ahead.clone());
        let give = move |data: &mut Data, _: &_| write(data, channels, &mut from.lock());
        let goes = lost.clone();
        let fails = move |error: cpal::Error| {
            use ErrorKind::{DeviceBusy, DeviceChanged, RealtimeDenied, Xrun};
            // After these it goes on by itself.
            if !matches!(error.kind(), DeviceBusy | DeviceChanged | RealtimeDenied | Xrun) {
                goes.store(true, Ordering::Relaxed);
            }
        };
        let stream = device.build_output_stream_raw(found.config(), found.sample_format(), give, fails, None);
        let stream = stream.ok()?;
        stream.play().ok()?;
        let (rate, now) = (f64::from(found.sample_rate()), Instant::now());
        Some(Self { rate, ahead, stream: Some(stream), since: now, opened: now, lost })
    }

    fn nowhere() -> Self {
        let now = Instant::now();
        Self { rate: 48_000.0, ahead: Arc::default(), stream: None, since: now, opened: now, lost: Arc::default() }
    }

    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Lets time take what a device would have.
    pub fn pass(&mut self) {
        if self.stream.is_none() {
            let count = (self.since.elapsed().as_secs_f64() * self.rate) as usize;
            self.since = Instant::now();
            self.ahead.lock().take(count);
        }
    }
}

impl Ahead {
    /// Puts another sound over what comes, this loud.
    pub fn mix(&mut self, sound: VecDeque<[f32; 2]>, loud: f32) {
        let long = self.samples.len().max(sound.len());
        self.samples.resize(long, [0.0; 2]);
        for (under, [left, right]) in self.samples.iter_mut().zip(sound) {
            *under = [under[0] + left * loud, under[1] + right * loud];
        }
    }

    fn take(&mut self, count: usize) {
        let count = count.min(self.samples.len());
        self.samples.drain(..count);
        self.taken += count as u64;
    }
}

type Writes = fn(&mut Data, usize, &mut Ahead);

fn writer(format: SampleFormat) -> Option<Writes> {
    Some(match format {
        SampleFormat::I8 => write::<i8>,
        SampleFormat::I16 => write::<i16>,
        SampleFormat::I24 => write::<cpal::I24>,
        SampleFormat::I32 => write::<i32>,
        SampleFormat::U8 => write::<u8>,
        SampleFormat::U16 => write::<u16>,
        SampleFormat::F32 => write::<f32>,
        SampleFormat::F64 => write::<f64>,
        _ => return None,
    })
}

/// Two channels go to the first two of the device, or to its only one together.
fn write<T: SizedSample + FromSample<f32>>(data: &mut Data, channels: usize, ahead: &mut Ahead) {
    for frame in data.as_slice_mut::<T>().unwrap_or_default().chunks_mut(channels) {
        let [left, right] = ahead.samples.pop_front().inspect(|_| ahead.taken += 1).unwrap_or_default();
        for (nth, sample) in frame.iter_mut().enumerate() {
            let value = match nth {
                0 if channels == 1 => (left + right) / 2.0,
                0 => left,
                1 => right,
                _ => 0.0,
            };
            *sample = T::from_sample_(value);
        }
    }
}

/// Plays it until its player goes, or says why it does not.
fn hear(
    bytes: Vec<u8>,
    from: f64,
    asked: &Receiver<Ask>,
    at: &Shared,
    open: &mut dyn FnMut() -> Option<Out>,
) -> Result<(), Text> {
    let mut reading = Reading::of(bytes).ok_or(UNREAD)?;
    at.lock().lasts = reading.lasts;
    if from > 0.0 {
        reading.to(from);
    }
    let mut out = Some(open().ok_or(SILENT)?);
    let of = at.lock().of;
    // Where the sound was when the speakers had taken nothing yet.
    let (mut start, mut over, mut step) = (from, false, 0.0);
    loop {
        // One is heard at a time.
        if at.lock().of != of {
            return Ok(());
        }
        if let Some(out) = &mut out {
            out.pass();
            let mut ahead = out.ahead.lock();
            while !over && ahead.samples.len() < (AHEAD * out.rate) as usize {
                match reading.next() {
                    Some((rate, piece)) => stretch(&piece, f64::from(rate) / out.rate, &mut step, &mut ahead.samples),
                    None => over = true,
                }
            }
            let mut now = at.lock();
            now.second = start + ahead.taken as f64 / out.rate;
            now.lasts = now.lasts.max(now.second);
            if over && ahead.samples.is_empty() {
                (now.is_on, now.second) = (false, 0.0);
            }
        }
        if let Some(gone) = out.take_if(|out| out.is_lost()) {
            // The person took their headset off: it goes on where it was, on the device that is there now.
            if gone.opened.elapsed() < BRIEF {
                return Err(SILENT);
            }
            (start, over) = (at.lock().second, false);
            reading.to(start);
            out = Some(open().ok_or(SILENT)?);
        }
        let ended = !at.lock().is_on;
        if ended && out.take().is_some() {
            (start, over) = (0.0, false);
            reading.to(0.0);
        }
        let wait = if out.is_some() { PACE } else { Duration::from_secs(3600) };
        match asked.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Ask::Turn) if out.is_some() => {
                // What was read ahead is read again.
                start = at.lock().second;
                out = None;
                over = false;
                reading.to(start);
                at.lock().is_on = false;
            }
            Ok(ask) => {
                if let Ask::To(second) = ask {
                    (start, over) = (second, false);
                    reading.to(second);
                }
                out = Some(open().ok_or(SILENT)?);
                let mut now = at.lock();
                (now.is_on, now.second) = (true, start);
            }
        }
    }
}

/// Puts a piece at the rate of the speakers: `by` of its samples for each of theirs.
pub fn stretch(piece: &[[f32; 2]], by: f64, step: &mut f64, to: &mut VecDeque<[f32; 2]>) {
    while *step < piece.len() as f64 {
        let (at, part) = (*step as usize, step.fract() as f32);
        let next = piece[(at + 1).min(piece.len() - 1)];
        to.push_back([0, 1].map(|side| piece[at][side] + (next[side] - piece[at][side]) * part));
        *step += by;
    }
    *step -= piece.len() as f64;
}
