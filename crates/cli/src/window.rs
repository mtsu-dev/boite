//! `boite window`: an agent looks at a window that somebody has open on this machine.

use crate::{
    args::Args,
    boite::{Boite, Said},
    usage,
};
use anyhow::Result;
use api::{
    rules::{Name, Program},
    threads::ThreadParams,
    windows::{
        Clip, ClipParams, Close, Crop, List, Screenshot, ScreenshotParams, Shot, Target, Unit, Watch, WatchParams,
        Window,
    },
};
use std::{
    path::{PathBuf, absolute},
    str::FromStr,
};

pub const HELP: &str = include_str!("window/help.txt");

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let answer = boite.call::<List>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = match (&answer.support.reason, answer.windows.is_empty()) {
        (Some(why), _) => vec![format!("window capture is unavailable here: {why}")],
        (None, true) => vec!["windows: none".into()],
        (None, false) => answer.windows.iter().map(line).collect(),
    };
    lines.push(match &answer.watch {
        Some(watch) => format!("Window panel: {} ({})", watch.window_id, watch.process),
        None => "Window panel: empty".into(),
    });
    Said::new(lines, &answer)
}

fn line(window: &Window) -> String {
    let Window { id, process, pid, width, height, minimized, title, excluded, .. } = window;
    let state = match (excluded, minimized) {
        (Some(true), _) => "  excluded",
        (_, true) => "  minimized",
        _ => "",
    };
    let title = title.as_ref().map(|title| format!("  \"{title}\"")).unwrap_or_default();
    format!("{id}  {process}  pid {pid}  {width}x{height}{state}{title}")
}

pub async fn screenshot(boite: Boite) -> Result<Said> {
    let params = ScreenshotParams {
        thread_id: boite.thread()?,
        target: target(&boite)?,
        output: output(&boite.args)?,
        max: whole(&boite.args, "--max")?,
        crop: boite
            .args
            .read_as("--crop", crop, |_| "window --crop takes x,y,w,h in pixels, or in fractions from 0 to 1".into())?,
    };
    let shot = boite.call::<Screenshot>(params).await?;
    Said::new(written(&shot), &shot)
}

pub async fn clip(boite: Boite) -> Result<Said> {
    let is_time = |seconds: &f64| seconds.is_finite() && *seconds >= 0.0;
    let seconds = |text: &str| text.parse().ok().filter(is_time);
    let seconds = boite.args.read_as("--seconds", seconds, |_| "window --seconds needs a number".into())?;
    let Some(seconds) = seconds else { usage!("window clip needs --seconds (at most 10)") };
    let params = ClipParams {
        thread_id: boite.thread()?,
        target: target(&boite)?,
        seconds,
        fps: whole(&boite.args, "--fps")?,
        output: output(&boite.args)?,
        max: whole(&boite.args, "--max")?,
    };
    let clip = boite.call::<Clip>(params).await?;
    let frames = format!("frames: {} over {} s at {} fps", clip.frames, clip.seconds, clip.fps);
    Said::new(written(&clip.sheet).into_iter().chain([frames]), &clip)
}

pub async fn watch(boite: Boite) -> Result<Said> {
    let (thread_id, target) = (boite.thread()?, target(&boite)?);
    let answer = boite.call::<Watch>(WatchParams { thread_id, target }).await?;
    let (id, process) = (answer.watch.window_id, &answer.watch.process);
    let line = format!("Window panel: {id} ({process}); nothing is captured until the user presses Show");
    Said::new([line], &answer)
}

pub async fn close(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let answer = boite.call::<Close>(ThreadParams { thread_id: boite.thread()? }).await?;
    let line = if answer.closed { "Window panel closed" } else { "the Window panel was already empty" };
    Said::new([line.into()], &answer)
}

fn target(boite: &Boite) -> Result<Target> {
    boite.no_more_than(0)?;
    let args = &boite.args;
    if ["--id", "--process", "--title"].into_iter().filter(|option| args.has(option)).count() != 1 {
        usage!("window needs exactly one of --id, --process or --title");
    }
    Ok(match (args.value("--id")?, args.text("--process")) {
        (Some(id), _) => Target::Id(id),
        (None, Some(process)) => Target::Process(Program(process.into())),
        (None, None) => Target::Title(Name(args.own("--title").unwrap_or_default())),
    })
}

fn whole<T: FromStr>(args: &Args, option: &str) -> Result<Option<T>> {
    args.read_as(option, |text| text.parse().ok(), |_| format!("window {option} needs a whole number"))
}

/// From where the command runs, which the core does not know.
fn output(args: &Args) -> Result<Option<PathBuf>> {
    Ok(args.text("--output").map(absolute).transpose()?)
}

/// `x,y,w,h`: fractions when none is over 1 and one has a point, else pixels.
fn crop(text: &str) -> Option<Crop> {
    let sides: Vec<f64> = text.split(',').map(|side| side.trim().parse()).collect::<Result<_, _>>().ok()?;
    let [x, y, width, height] = sides[..] else { return None };
    let is_fraction = text.contains('.') && sides.iter().all(|side| *side <= 1.0);
    Some(Crop { x, y, width, height, unit: if is_fraction { Unit::Fraction } else { Unit::Px } })
}

fn written(Shot { window_id, process, path, size, source }: &Shot) -> Vec<String> {
    let tokens = (u64::from(size.width) * u64::from(size.height)).div_ceil(750);
    let (size, source) = (format!("{}x{}", size.width, size.height), format!("{}x{}", source.width, source.height));
    vec![
        format!("path: {path}"),
        format!("size: {size} pixels (window {source}), about {tokens} tokens to read"),
        format!("window: {window_id} ({process})"),
    ]
}

#[cfg(test)]
mod tests {
    use super::crop;
    use api::windows::Unit;

    #[test]
    fn a_part_is_typed_in_pixels_or_in_fractions() {
        let half = crop("0.5,0,0.5,1").unwrap();
        assert_eq!((half.x, half.height, half.unit), (0.5, 1.0, Unit::Fraction));
        assert_eq!(crop("0, 0, 1, 1").unwrap().unit, Unit::Px);
        assert_eq!(crop("10,20,300,1.5").unwrap().unit, Unit::Px);
        assert!(crop("1,2,3").is_none() && crop("a,b,c,d").is_none());
    }
}
