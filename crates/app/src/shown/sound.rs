//! A sound of a conversation, heard here. A thread reads it from memory and keeps the speakers a moment ahead; what is
//! drawn only looks at where it is.

use super::saved::{Want, Which};
use crate::{
    app::Order,
    sheet::{Look, Setter, meta, press, ring},
    texts::{PAUSE, Text},
    theme::icon,
};
use cpal::{
    Data, FromSample, SampleFormat, SizedSample, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use egui::{Context, Id, Key, Rect, Role, Sense, Ui, WidgetInfo, mutex::Mutex, pos2, vec2};
use std::{
    collections::VecDeque,
    env,
    io::Cursor,
    sync::{
        Arc,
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
        *at.lock() = At { of: Some(of), second: from, is_on: true, ..At::default() };
        thread::spawn(move || {
            let told = hear(bytes, from, &asked, &at);
            let mut now = at.lock();
            // Another one may have begun.
            if now.of == Some(of) {
                (now.is_on, now.trouble) = (false, told.err());
            }
            drop(now);
            ctx.request_repaint();
        });
        Self { of, asks }
    }

    /// Whether it still listens: it does not once its sound could not be read.
    pub fn turn(&self) -> bool {
        self.asks.send(Ask::Turn).is_ok()
    }

    pub fn to(&self, second: f64) -> bool {
        self.asks.send(Ask::To(second)).is_ok()
    }
}

/// What is read of a sound, in two channels.
struct Reading {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    lasts: f64,
}

impl Reading {
    fn of(bytes: Vec<u8>) -> Option<Self> {
        let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let probe = symphonia::default::get_probe();
        let format = probe.probe(&Hint::new(), source, Default::default(), Default::default()).ok()?;
        let track = format.default_track(TrackType::Audio)?;
        let params = track.codec_params.as_ref()?.audio()?;
        let decoder = symphonia::default::get_codecs().make_audio_decoder(params, &Default::default()).ok()?;
        let whole = track.time_base.zip(track.duration).and_then(|(base, lasts)| base.calc_duration(lasts));
        let counted = || Some(track.num_frames? as f64 / f64::from(params.sample_rate?));
        let lasts = whole.map(|lasts| lasts.as_secs_f64()).or_else(counted).unwrap_or_default();
        let track = track.id;
        Some(Self { format, decoder, track, lasts })
    }

    /// The next piece with its rate, or nothing at the end.
    fn next(&mut self) -> Option<(u32, Vec<[f32; 2]>)> {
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
struct Ahead {
    samples: VecDeque<[f32; 2]>,
    taken: u64,
}

/// The way out: a device, or nothing at all for a test.
struct Out {
    rate: f64,
    ahead: Arc<Mutex<Ahead>>,
    _stream: Option<Stream>,
    since: Instant,
}

impl Out {
    fn open() -> Option<Self> {
        let ahead = Arc::<Mutex<Ahead>>::default();
        if env::var_os(NOWHERE).is_some() {
            return Some(Self { rate: 48_000.0, ahead, _stream: None, since: Instant::now() });
        }
        let device = cpal::default_host().default_output_device()?;
        let found = device.default_output_config().ok()?;
        let write = writer(found.sample_format())?;
        let (channels, from) = (usize::from(found.channels()).max(1), ahead.clone());
        let give = move |data: &mut Data, _: &_| write(data, channels, &mut from.lock());
        let stream = device.build_output_stream_raw(found.config(), found.sample_format(), give, |_| {}, None);
        let stream = stream.ok()?;
        stream.play().ok()?;
        Some(Self { rate: f64::from(found.sample_rate()), ahead, _stream: Some(stream), since: Instant::now() })
    }

    /// Lets time take what a device would have.
    fn pass(&mut self) {
        if self._stream.is_none() {
            let count = (self.since.elapsed().as_secs_f64() * self.rate) as usize;
            self.since = Instant::now();
            self.ahead.lock().take(count);
        }
    }
}

impl Ahead {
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
fn hear(bytes: Vec<u8>, from: f64, asked: &Receiver<Ask>, at: &Shared) -> Result<(), Text> {
    let mut reading = Reading::of(bytes).ok_or(UNREAD)?;
    at.lock().lasts = reading.lasts;
    if from > 0.0 {
        reading.to(from);
    }
    let mut out = Some(Out::open().ok_or(SILENT)?);
    // Where the sound was when the speakers had taken nothing yet.
    let (mut start, mut over, mut step) = (from, false, 0.0);
    loop {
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
                out = Some(Out::open().ok_or(SILENT)?);
                let mut now = at.lock();
                (now.is_on, now.second) = (true, start);
            }
        }
    }
}

/// Puts a piece at the rate of the speakers: `by` of its samples for each of theirs.
fn stretch(piece: &[[f32; 2]], by: f64, step: &mut f64, to: &mut VecDeque<[f32; 2]>) {
    while *step < piece.len() as f64 {
        let (at, part) = (*step as usize, step.fract() as f32);
        let next = piece[(at + 1).min(piece.len() - 1)];
        to.push_back([0, 1].map(|side| piece[at][side] + (next[side] - piece[at][side]) * part));
        *step += by;
    }
    *step -= piece.len() as f64;
}

/// A second as a clock writes it.
fn clock(second: f64) -> String {
    let all = second as u64;
    if all >= 3600 {
        format!("{}:{:02}:{:02}", all / 3600, all % 3600 / 60, all % 60)
    } else {
        format!("{}:{:02}", all / 60, all % 60)
    }
}

/// Draws the button, the line of its time and where it is in it.
pub fn show(ui: &Ui, set: &Setter, rect: Rect, (of, name): (Which, &str), orders: &mut Vec<Order>) {
    let (theme, words, id) = (set.theme, set.words, Id::unique(("sound", of)));
    let now = Some(*shared(ui.ctx()).lock()).filter(|now| now.of == Some(of)).unwrap_or_default();
    let middle = rect.center().y;
    let button = Rect::from_center_size(pos2(rect.left() + 15.0, middle), vec2(30.0, 30.0));
    let (mark, does) = if now.is_on { (icon::PAUSE, PAUSE) } else { (icon::PLAY, HEAR) };
    let does = words.say(does);
    if press(ui, id.with("does"), button, &format!("{does}: {name}"), Look::Bare, theme).on_hover_text(does).clicked() {
        orders.push(Order::File(of, Want::Play));
    }
    let mark = set.icon(mark, 16.0, theme.foreground);
    ui.painter().galley(button.center() - mark.size() / 2.0, mark, theme.foreground);
    if let Some(trouble) = now.trouble {
        let said = set.text(
            words.say(trouble),
            crate::theme::Theme::text(crate::theme::Face::Text, 13.0, theme.danger),
            rect.width() - 40.0,
        );
        ui.painter().galley(pos2(button.right() + 8.0, middle - said.size().y / 2.0), said, theme.danger);
        return;
    }
    let time = if now.lasts > 0.0 { format!("{} / {}", clock(now.second), clock(now.lasts)) } else { String::new() };
    let time = meta(set, time, theme.muted);
    let end = rect.right() - 6.0 - if time.size().x > 0.0 { time.size().x + 10.0 } else { 0.0 };
    ui.painter().galley(pos2(rect.right() - 6.0 - time.size().x, middle - time.size().y / 2.0), time, theme.muted);
    let line = Rect::from_min_max(pos2(button.right() + 10.0, middle - 2.0), pos2(end, middle + 2.0));
    let part = if now.lasts > 0.0 { (now.second / now.lasts).clamp(0.0, 1.0) as f32 } else { 0.0 };
    ui.painter().rect_filled(line, 2, theme.surface_3);
    let knob = pos2(line.left() + line.width() * part, middle);
    ui.painter().rect_filled(line.with_max_x(knob.x), 2, theme.accent);
    if now.lasts > 0.0 {
        ui.painter().circle_filled(knob, 5.0, theme.accent);
        let said = ui.interact(line.expand2(vec2(4.0, 10.0)), id.with("at"), Sense::click_and_drag());
        said.widget_info(|| WidgetInfo {
            value: Some(now.second),
            ..WidgetInfo::labeled(Role::Slider, true, words.fill(PLACE, name))
        });
        let pointed = said.interact_pointer_pos().filter(|_| said.drag_stopped() || said.clicked());
        let mut goal = pointed.map(|at| f64::from((at.x - line.left()) / line.width()) * now.lasts);
        if said.has_focus() {
            ring(ui, line.expand(6.0), theme);
            let by = ui.input(|input| {
                f64::from(i8::from(input.key_pressed(Key::ArrowRight)) - i8::from(input.key_pressed(Key::ArrowLeft)))
            });
            goal = goal.or((by != 0.0).then_some(now.second + by * 5.0));
        }
        orders.extend(goal.map(|second| Order::File(of, Want::From(second.clamp(0.0, now.lasts)))));
    }
    if now.is_on {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_goes_at_the_rate_of_the_speakers() {
        let piece: Vec<_> = (0..441).map(|at| [at as f32, -(at as f32)]).collect();
        let (mut to, mut step) = (VecDeque::new(), 0.0);
        for _ in 0..100 {
            stretch(&piece, 44_100.0 / 48_000.0, &mut step, &mut to);
        }
        assert!((to.len() as i64 - 48_000).abs() <= 1, "{}", to.len());
        assert!((to[2][0] - 1.8375).abs() < 1e-3 && to[2][1] == -to[2][0]);
    }

    #[test]
    fn a_time_is_written_as_on_a_clock() {
        assert_eq!([0.0, 9.9, 75.0, 3725.0].map(clock), ["0:00", "0:09", "1:15", "1:02:05"]);
    }
}
