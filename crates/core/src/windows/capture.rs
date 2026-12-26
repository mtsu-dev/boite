//! A picture of a window, or several over a few seconds, written to a file and shown in the conversation.

use super::{
    active, granted,
    output::{place, write},
    picture::{self, Sheet},
    process, told,
};
use crate::{
    App, artifacts,
    attachments::{self, in_background},
    error::{Error, Result, log, refuse},
    router::Ctx,
};
use api::{
    Time,
    messages::Part,
    threads::Thread,
    windows::{CaptureKind, ClipParams, Clipped, FASTEST, LONGEST, ScreenshotParams, Shot, Size, Taken, WindowId},
};
use host::windows::{View, Window};
use image::RgbImage;
use std::{
    path::PathBuf,
    thread::sleep,
    time::{Duration, Instant},
};

/// How many pictures a clip takes in a second when nobody says it.
const RATE: u32 = 2;
/// The shortest clip, in seconds.
const SHORTEST: f64 = 0.5;

/// A capture that somebody allowed.
struct Capture {
    app: &'static App,
    thread: Thread,
    window: Window,
    path: PathBuf,
}

pub async fn screenshot(ctx: Ctx, asked: ScreenshotParams) -> Result<Shot> {
    let (app, thread) = (ctx.app, active(ctx.app, asked.thread_id)?);
    let (most, crop) = (picture::longest(asked.max)?, asked.crop.map(picture::check).transpose()?);
    let path = place(app, &thread, asked.output.as_deref())?;
    let (window, _) = granted(ctx, &thread, &asked.target, CaptureKind::Screenshot).await?;
    let capture = Capture { app, thread, window, path };
    in_background(move || {
        let whole = look(&mut View::open(capture.window.id).map_err(told)?, &capture.window)?;
        let source = picture::size(&whole);
        let seen = crop.map_or(Ok(whole.clone()), |crop| picture::cut(&whole, crop))?;
        let picture = picture::fit(seen, most);
        capture.keep(taken(CaptureKind::Screenshot, &capture.window, source), picture.clone(), picture)
    })
    .await
}

pub async fn clip(ctx: Ctx, asked: ClipParams) -> Result<Clipped> {
    let (app, thread, most) = (ctx.app, active(ctx.app, asked.thread_id)?, picture::longest(asked.max)?);
    let (seconds, fps) = (asked.seconds, asked.fps.unwrap_or(RATE));
    if !(SHORTEST..=LONGEST).contains(&seconds) || !(1..=FASTEST).contains(&fps) {
        let expected = format!("{SHORTEST} to {LONGEST} seconds, at 1 to {FASTEST} pictures each");
        return Err(Error::Invalid(format!("windows.clip: expected {expected}")));
    }
    let path = place(app, &thread, asked.output.as_deref())?;
    let (window, _) = granted(ctx, &thread, &asked.target, CaptureKind::Clip).await?;
    let capture = Capture { app, thread, window, path };
    let frames = ((seconds * f64::from(fps)).round() as u32).max(1);
    in_background(move || {
        let (window, mut view) = (&capture.window, View::open(capture.window.id).map_err(told)?);
        let (first, start) = (look(&mut view, window)?, Instant::now());
        let source = picture::size(&first);
        let mut sheet = Sheet::new(frames, source, most);
        sheet.lay(&first, 0.0);
        for n in 1..frames {
            sleep((start + Duration::from_secs(1) * n / fps).saturating_duration_since(Instant::now()));
            let at = start.elapsed().as_secs_f64();
            sheet.lay(&look(&mut view, window)?, at);
        }
        let taken = Taken { frames: Some(frames), ..taken(CaptureKind::Clip, window, source) };
        Ok(Clipped { sheet: capture.keep(taken, sheet.into_picture(), first)?, frames, seconds, fps })
    })
    .await
}

impl Capture {
    /// Writes the picture to its file, and says in the conversation that it was taken: `taken` has the size of the
    /// window, and `shown` is what its card has a small copy of.
    fn keep(&self, taken: Taken, picture: RgbImage, shown: RgbImage) -> Result<Shot> {
        let (source, size, bytes) = (taken.size, picture::size(&picture), picture::png(picture)?);
        write(&self.path, &bytes)?;
        let (id, process) = (taken.window_id, taken.process.clone());
        // Never its title, nor what it shows.
        log!("window {id} of {process} was captured, {}x{}", size.width, size.height);
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let path = self.path.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let mut taken = Taken { size, thumbnail: Some(picture::thumbnail(shown)?), path: Some(path.clone()), ..taken };
        let mut parts = vec![];
        if !self.thread.is_private() {
            let copy = artifacts::of_window(attachments::write(self.app, &bytes, &name, "image/png")?, name.into());
            taken.artifact_id = Some(copy.id.clone());
            parts.push(Part::Artifact(copy));
        }
        parts.insert(0, Part::WindowCapture(taken));
        self.app.write(|tx| artifacts::say_now(tx, self.thread.id, &parts))?;
        Ok(Shot { window_id: id, process, path, size, source })
    }
}

/// What a window shows now.
pub fn look(view: &mut View, window: &Window) -> Result<RgbImage> {
    let picture = view.picture().map_err(told)?;
    let is_black = picture.is_black();
    match RgbImage::from_raw(picture.width, picture.height, picture.pixels) {
        Some(picture) if !is_black => Ok(picture),
        _ => refuse!(
            { "says": "window-black", "name": process(window) },
            "The picture of {} is black: a game that has the whole screen and a protected film cannot be captured.",
            process(window)
        ),
    }
}

pub fn taken(kind: CaptureKind, window: &Window, size: Size) -> Taken {
    Taken {
        kind,
        window_id: WindowId(window.id),
        process: process(window),
        size,
        at: Time::now(),
        thumbnail: None,
        path: None,
        frames: None,
        artifact_id: None,
    }
}
