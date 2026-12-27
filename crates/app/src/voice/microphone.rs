//! The microphones of this machine. Nothing else knows how sound is read from them, and nothing here runs before a
//! person speaks or opens the page where they choose one.

use super::sound::Clip;
use crate::texts::Text;
use cpal::{
    Data, ErrorKind, FromSample, SampleFormat, SizedSample, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    env, fs,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// A WAV file that a test has heard in the place of a microphone, at the pace of time.
const PLAYED: &str = "BOITE_MICROPHONE";
const PACE: Duration = Duration::from_millis(20);

/// One microphone is open at a time: the next waits until the last one let go of its device.
static OPEN: Mutex<()> = Mutex::new(());

/// Sound of one voice, at the rate of its microphone.
pub struct Piece {
    pub rate: u32,
    pub samples: Vec<f32>,
}

/// Why there is no sound, or no more of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// This machine has none.
    Missing,
    /// The one that was chosen is not there.
    Away,
    /// Another program has it.
    Held,
    Denied,
    /// It went away while it was heard.
    Unplugged,
    Failed,
}

impl Trouble {
    pub const fn text(self) -> Text {
        match self {
            Self::Missing => Text(
                "No microphone was found. Connect one and try again.",
                "Aucun micro trouvé. Branchez-en un et réessayez.",
            ),
            Self::Away => Text(
                "The selected microphone is unavailable. Choose another input.",
                "Le micro choisi est indisponible. Choisissez un autre micro.",
            ),
            Self::Held => Text(
                "The microphone is unavailable. Check whether another app is using it.",
                "Le micro est indisponible. Vérifiez qu'une autre application ne l'utilise pas.",
            ),
            Self::Denied => Text(
                "Microphone permission was denied. Allow it in your system settings, then try again.",
                "L'accès au micro a été refusé. Autorisez-le dans les réglages du système, puis réessayez.",
            ),
            Self::Unplugged => Text(
                "The microphone was disconnected. Choose another input and try again.",
                "Le micro a été débranché. Choisissez un autre micro et réessayez.",
            ),
            Self::Failed => Text("Could not record audio. Try again.", "Enregistrement impossible. Réessayez."),
        }
    }
}

/// One that is open. Its device closes when this goes.
pub struct Microphone(Sender<()>);

type Tell = Arc<dyn Fn(Result<Piece, Trouble>) + Send + Sync>;

impl Microphone {
    /// Opens the one of this name, or that of the system without a name. `hear` has each piece as it comes, or why
    /// there is none, and says whether it wants more.
    pub fn open(name: &str, hear: impl Fn(Result<Piece, Trouble>) -> bool + Send + Sync + 'static) -> Self {
        let (close, closed) = channel();
        let (name, enough) = (name.to_string(), close.clone());
        let tell: Tell = Arc::new(move |heard| {
            if !hear(heard) {
                let _ = enough.send(());
            }
        });
        thread::spawn(move || {
            let _alone = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
            // It may be over before the last one let go.
            if closed.try_recv().is_err() {
                listen(&name, &closed, &tell);
            }
        });
        Self(close)
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// Hears it until it is closed.
fn listen(name: &str, closed: &Receiver<()>, tell: &Tell) {
    if let Some(file) = env::var_os(PLAYED) {
        return play(file.as_ref(), closed, tell);
    }
    match device(name).and_then(|device| stream(&device, tell).map_err(|error| before(error.kind(), name))) {
        Ok(_heard) => drop(closed.recv()),
        Err(trouble) => tell(Err(trouble)),
    }
}

/// The names a person knows their microphones by.
pub fn names() -> Vec<String> {
    if let Some(file) = env::var_os(PLAYED) {
        return Path::new(&file).file_stem().map(|name| name.to_string_lossy().into()).into_iter().collect();
    }
    let mut names = Vec::new();
    for device in cpal::default_host().input_devices().into_iter().flatten() {
        names.extend(called(&device).filter(|name| !names.contains(name)));
    }
    names
}

/// ALSA has each microphone once for every way to open it: only the way that converts what it gives is one to choose.
fn called(device: &cpal::Device) -> Option<String> {
    let about = device.description().ok()?;
    let plain = device.id().ok()?.host().name() != "ALSA";
    let one = plain || about.driver().is_some_and(|way| way.starts_with("plughw:"));
    one.then(|| about.name().into())
}

fn device(name: &str) -> Result<cpal::Device, Trouble> {
    let host = cpal::default_host();
    if name.is_empty() {
        return host.default_input_device().ok_or(Trouble::Missing);
    }
    let mut all = host.input_devices().map_err(|error| before(error.kind(), name))?;
    all.find(|device| called(device).as_deref() == Some(name)).ok_or(Trouble::Away)
}

fn stream(device: &cpal::Device, tell: &Tell) -> Result<Stream, cpal::Error> {
    let found = device.default_input_config()?;
    let (channels, rate, format) = (found.channels().into(), found.sample_rate(), found.sample_format());
    let mono = reader(format).ok_or(ErrorKind::UnsupportedConfig)?;
    let (heard, lost) = (tell.clone(), tell.clone());
    let stream = device.build_input_stream_raw(
        found.config(),
        format,
        move |data, _| heard(Ok(Piece { rate, samples: mono(data, channels) })),
        move |error| after(error.kind()).into_iter().for_each(|trouble| lost(Err(trouble))),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

/// How the samples of a format are read.
fn reader(format: SampleFormat) -> Option<fn(&Data, usize) -> Vec<f32>> {
    Some(match format {
        SampleFormat::I8 => mono::<i8>,
        SampleFormat::I16 => mono::<i16>,
        SampleFormat::I24 => mono::<cpal::I24>,
        SampleFormat::I32 => mono::<i32>,
        SampleFormat::U8 => mono::<u8>,
        SampleFormat::U16 => mono::<u16>,
        SampleFormat::F32 => mono::<f32>,
        SampleFormat::F64 => mono::<f64>,
        _ => return None,
    })
}

fn mono<T: SizedSample>(data: &Data, channels: usize) -> Vec<f32>
where
    f32: FromSample<T>,
{
    let all: Vec<f32> = data.as_slice::<T>().unwrap_or_default().iter().map(|one| f32::from_sample_(*one)).collect();
    one_voice(&all, channels)
}

/// Those after the first two are empty on most devices, and would only make the voice weaker.
fn one_voice(all: &[f32], channels: usize) -> Vec<f32> {
    let used = channels.clamp(1, 2);
    all.chunks_exact(channels.max(1)).map(|at| at[..used].iter().sum::<f32>() / used as f32).collect()
}

/// Why it does not open.
fn before(error: ErrorKind, name: &str) -> Trouble {
    match error {
        ErrorKind::DeviceBusy | ErrorKind::ResourceExhausted => Trouble::Held,
        ErrorKind::PermissionDenied => Trouble::Denied,
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable if name.is_empty() => Trouble::Missing,
        ErrorKind::DeviceNotAvailable => Trouble::Away,
        _ => Trouble::Failed,
    }
}

/// What ends one that was heard. The rest is a moment that was missed, or a device that the system changed by itself.
fn after(error: ErrorKind) -> Option<Trouble> {
    match error {
        ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => None,
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => Some(Trouble::Unplugged),
        ErrorKind::DeviceBusy => Some(Trouble::Held),
        ErrorKind::PermissionDenied => Some(Trouble::Denied),
        _ => Some(Trouble::Failed),
    }
}

/// Has the file heard as it would be said, then silence.
fn play(file: &Path, closed: &Receiver<()>, tell: &Tell) {
    let Some(clip) = fs::read(file).ok().and_then(|bytes| Clip::read(&bytes)) else {
        return tell(Err(Trouble::Missing));
    };
    let all = one_voice(&clip.samples, clip.channels);
    let (start, mut said) = (Instant::now(), 0);
    while closed.recv_timeout(PACE) == Err(RecvTimeoutError::Timeout) {
        let now = (start.elapsed().as_secs_f64() * f64::from(clip.rate)) as usize;
        let samples = (said..now).map(|at| all.get(at).copied().unwrap_or_default()).collect();
        tell(Ok(Piece { rate: clip.rate, samples }));
        said = now;
    }
}

#[cfg(test)]
mod tests {
    use super::one_voice;

    #[test]
    fn a_device_has_one_voice_whatever_its_channels() {
        for (channels, all, voice) in [
            (1, &[0.1, 0.2][..], &[0.1, 0.2][..]),
            (2, &[0.2, 0.4, -0.2, 0.2], &[0.3, 0.0]),
            // A piece that ends in the middle of a frame.
            (4, &[0.2, 0.4, 0.0, 0.0, 0.5], &[0.3]),
            (8, &[0.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], &[0.5]),
        ] {
            let said = one_voice(all, channels);
            assert_eq!(said.len(), voice.len(), "{channels} channels");
            assert!(said.iter().zip(voice).all(|(one, other)| (one - other).abs() < 1e-6), "{channels} channels");
        }
    }
}
