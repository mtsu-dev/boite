//! A sound of a conversation, heard here. A thread reads it from memory and keeps the speakers a moment ahead; what is
//! drawn only looks at where it is.

mod line;
pub mod loud;
#[cfg_attr(target_arch = "wasm32", path = "../browser/player.rs")]
mod player;
#[cfg(test)]
mod tests;

pub use line::{clock, show, slide};
pub use loud::{Loud, wear};
pub use player::Player;

use super::Which;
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
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use symphonia::core::{
    codecs::audio::AudioDecoder,
    errors::Error,
    formats::{FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::{MediaSource, MediaSourceStream},
    units::Time,
};
use web_time::Instant;

pub const HEAR: Text = Text("Play", "Écouter");
pub(super) const PLACE: Text = Text("Position in {}", "Position dans {}");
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
/// How much the loudness of one sample may differ from that of the one before.
const STEP: f32 = 0.002;
/// The rates of a sound, in samples a second. A file can say any other, down to none.
const RATES: std::ops::RangeInclusive<u32> = 1_000..=1_000_000;

/// Where the one that is heard is.
#[derive(Clone, Copy, Default)]
struct At {
    of: Option<Which>,
    /// Which player that is: the same thing can be heard again.
    number: u64,
    second: f64,
    /// When that was told, once the speakers took something.
    told: Option<Instant>,
    lasts: f64,
    is_on: bool,
    trouble: Option<Text>,
}

type Shared = Arc<Mutex<At>>;

fn shared(ctx: &Context) -> Shared {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Shared>(Id::unique("the sound that is heard")).clone())
}

/// Another one is heard from now on, from this second. Gives its number, and where it says how far it is.
fn begins(ctx: &Context, of: Which, second: f64) -> (u64, Shared) {
    static NUMBER: AtomicU64 = AtomicU64::new(1);
    let (number, at) = (NUMBER.fetch_add(1, Ordering::Relaxed), shared(ctx));
    *at.lock() = At { of: Some(of), number, second, is_on: true, ..At::default() };
    (number, at)
}

/// Where the sound of a film is.
#[derive(Clone, Copy, Debug)]
pub enum Heard {
    /// At this second, or about to begin.
    Here(Option<f64>),
    /// It is over, or there is none to hear. It `is_none` when the film has none that can be read.
    Over { is_none: bool },
    /// Something else is heard now.
    Other,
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
        Self::from(Box::new(Cursor::new(bytes)))
    }

    fn from(source: Box<dyn MediaSource>) -> Option<Self> {
        let source = MediaSourceStream::new(source, Default::default());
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
    volume: Arc<loud::Volume>,
    /// What the last sample was multiplied by.
    gain: Option<f32>,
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

    /// The next sample as loud as the person wants it. It gets there little by little: a step in it is heard as a click.
    fn next(&mut self, wanted: f32) -> [f32; 2] {
        let Some(sample) = self.samples.pop_front() else { return [0.0; 2] };
        self.taken += 1;
        let gain = self.gain.map_or(wanted, |gain| gain + (wanted - gain).clamp(-STEP, STEP));
        self.gain = Some(gain);
        sample.map(|side| side * gain)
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
    let wanted = ahead.volume.gain();
    for frame in data.as_slice_mut::<T>().unwrap_or_default().chunks_mut(channels) {
        let [left, right] = ahead.next(wanted);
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
