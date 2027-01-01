//! A film as one JPEG after another, for a client that plays none. `ffmpeg` makes them, a few milliseconds after each
//! picture of the film.

use super::view::JPEG;
use crate::{error::log, reel::Roll};
use anyhow::{Context, Result, bail};
use api::mobiles::{After, Picture};
use base64::prelude::{BASE64_STANDARD, Engine};
use std::{path::Path, process::Stdio, sync::Arc};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
};

/// Comes before a picture. Sent after each of them, it says at once that this one is whole.
const NEXT: &[u8] = &[0, 0, 0, 1, 9, 0xf0];
const LARGEST: usize = 16 << 20;

/// Goes on while both go on: the film for whoever makes these, and these for whoever watches.
pub async fn make(film: Arc<Roll>, pictures: Arc<Roll>) {
    let why = tokio::select! {
        () = pictures.asked.forgotten() => None,
        ended = develop(&film, &pictures) => ended.err().map(|error| format!("{error:#}")),
    };
    if let Some(why) = &why {
        log!("no pictures of a screen: {why}");
    }
    pictures.end(why);
}

async fn develop(film: &Roll, pictures: &Roll) -> Result<()> {
    let missing = "this window shows pictures that ffmpeg makes, and the machine of the conversation has no ffmpeg";
    let program = host::locate("ffmpeg").context(missing)?;
    loop {
        film.wait(None).await;
        let picture = {
            let reel = film.reel.borrow();
            if let Some(end) = &reel.end {
                return end.why.clone().map_or(Ok(()), |why| bail!(why));
            }
            reel.picture()
        };
        let Some(picture) = picture else { continue };
        pictures.reel.send_modify(|reel| {
            reel.screen = Some(picture.screen);
            reel.begin(picture.size, Some(JPEG.into()));
        });
        let mut child = start(&program)?;
        let (takes, gives) = (child.stdin.take().context("it has an input")?, child.stdout.take());
        let gives = BufReader::new(gives.context("it has an output")?);
        tokio::select! {
            fed = feed(film, picture, takes) => fed?,
            lost = read(pictures, gives) => lost?,
        }
    }
}

fn start(program: &Path) -> Result<Child> {
    let mut command = Command::new(program);
    command.args(["-hide_banner", "-loglevel", "quiet", "-probesize", "32", "-flags", "low_delay", "-threads", "1"]);
    command.args(["-f", "h264", "-i", "pipe:0", "-an", "-fps_mode", "passthrough", "-c:v", "mjpeg", "-q:v", "5"]);
    command.args(["-pix_fmt", "yuvj420p", "-threads", "1", "-flush_packets", "1", "-f", "mpjpeg", "pipe:1"]);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    command.spawn().context("ffmpeg could not be started")
}

/// Gives it one film, until that one begins again or ends.
async fn feed(film: &Roll, picture: Picture, mut takes: impl AsyncWriteExt + Unpin) -> Result<()> {
    let mut after = After { id: picture.id, seq: 0 };
    loop {
        film.wait(Some(&after)).await;
        let news: Vec<_> = {
            let reel = film.reel.borrow();
            if reel.end.is_some() || reel.id != after.id {
                return Ok(());
            }
            reel.news(Some(&after)).cloned().collect()
        };
        for chunk in news {
            after.seq = chunk.seq;
            takes.write_all(&BASE64_STANDARD.decode(chunk.base64)?).await.context("ffmpeg stopped")?;
            takes.write_all(NEXT).await.context("ffmpeg stopped")?;
        }
    }
}

/// Each picture comes after a few lines, one of which says how long it is.
async fn read(pictures: &Roll, mut gives: impl AsyncBufRead + Unpin) -> Result<()> {
    let mut size = 0;
    loop {
        let mut line = String::new();
        if gives.read_line(&mut line).await.context("ffmpeg made no picture")? == 0 {
            bail!("ffmpeg stopped");
        }
        if let Some((name, value)) =
            line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        {
            size = value.trim().parse().with_context(|| format!("ffmpeg said {name} {value}"))?;
        } else if line.trim().is_empty() && (1..=LARGEST).contains(&size) {
            let mut picture = vec![0; size];
            gives.read_exact(&mut picture).await.context("ffmpeg stopped")?;
            size = 0;
            pictures.reel.send_modify(|reel| reel.add(true, 0, &picture));
        }
    }
}
