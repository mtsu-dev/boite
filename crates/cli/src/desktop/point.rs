//! `boite desktop point`: a Dexter server of the owner moves the mouse until it did what it was told.

use crate::{
    boite::{Boite, Said},
    usage,
};
use anyhow::Result;
use api::desktop::{End, POINTING, Point, PointParams, Pointed, PointerStatus, Until};

pub fn told(PointerStatus { support, url, key_saved }: &PointerStatus) -> String {
    if let Some(why) = &support.reason {
        return format!("point unavailable: {why}");
    }
    let url = url.as_ref().map(|url| format!(" {url}")).unwrap_or_default();
    format!("point: Dexter server{url}, {} saved", if *key_saved { "key" } else { "no key" })
}

pub async fn point(boite: &Boite, rest: &[String]) -> Result<Said> {
    // What follows `--` is a text, whatever it looks like. `point` itself is counted there.
    let typed = boite.args.before_text.map_or(rest.len(), |before| before.saturating_sub(1));
    let (typed, text) = rest.split_at(typed);
    let (mut timeout_seconds, mut until, mut words) = (None, None, vec![]);
    let mut typed = typed.iter();
    while let Some(word) = typed.next() {
        match word.as_str() {
            "--timeout" => {
                let seconds = typed.next().and_then(|seconds| seconds.parse().ok());
                let Some(seconds) = seconds.filter(|seconds| POINTING.contains(seconds)) else {
                    usage!("desktop point --timeout takes 1 to {} seconds", POINTING.end())
                };
                timeout_seconds = Some(seconds);
            }
            "--until" => {
                until = Some(match typed.next().map(String::as_str) {
                    Some("done") => Until::Done,
                    Some("release") => Until::Release,
                    _ => usage!(
                        "desktop point --until takes done (the server says the instruction is done) or release (the \
                         first button release)"
                    ),
                });
            }
            _ => words.push(word.as_str()),
        }
    }
    words.extend(text.iter().map(String::as_str));
    words.retain(|word| !word.is_empty());
    let instruction = words.join(" ").trim().to_string();
    if instruction.is_empty() {
        usage!("desktop point needs an instruction, such as: boite desktop point \"Click the Save button\"");
    }
    let asked = PointParams { thread_id: boite.thread()?, instruction, timeout_seconds, until };
    let answer = boite.call::<Point>(asked).await?;
    let said = Said::new([line(&answer)?], &answer)?;
    let hint = match answer.end {
        End::Complete | End::Released => return Ok(said),
        End::Impossible => "the model found no way to do it here",
        End::TimedOut => "check the screen with boite desktop screenshot before trying again",
        End::Stopped => "the turn ended or the desktop stopped",
    };
    Ok(Said { errors: format!("{hint}\n"), ..said.failed() })
}

fn line(Pointed { end, steps, frames, seconds, model }: &Pointed) -> Result<String> {
    let end = serde_json::to_value(end)?;
    let s = |count: &u32| if *count == 1 { "" } else { "s" };
    let model = model.as_ref().map(|model| format!(" ({model})")).unwrap_or_default();
    Ok(format!(
        "{} in {seconds:.2} s, {steps} model step{}, {frames} frame{}{model}",
        end.as_str().unwrap_or_default(),
        s(steps),
        s(frames)
    ))
}
