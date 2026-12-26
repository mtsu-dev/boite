//! What the screen of a device shows, and what `adb` can type and touch on it.

use super::{Target, film, films, ready, scrcpy::code, sdk};
use crate::{
    App,
    attachments::in_background,
    error::{Result, refuse},
    router::Ctx,
    token,
    windows::picture::{fit, jpeg},
};
use api::{
    Time,
    mobiles::{Act, DeviceParams, FrameParams, Framed, InputParams, Key, Kind, MobileId, Platform, Sent, Shot, Via},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use image::{ImageDecoder as _, ImageFormat, codecs::png::PngDecoder};
use sdk::{LIMIT, Ran, run};
use std::{
    fs,
    hash::{DefaultHasher, Hasher as _},
    io::Cursor,
    ops::RangeInclusive,
    path::Path,
    sync::Arc,
    time::Duration,
};

/// All who look within this time see one picture.
const SHARED: Duration = Duration::from_millis(200);
const WIDTHS: RangeInclusive<u32> = 160..=3840;
const QUALITIES: RangeInclusive<u8> = 20..=90;
/// The longest side of a screen.
const LONGEST: u32 = 16_384;

/// What a screen shows, as a PNG.
pub struct Picture {
    png: Vec<u8>,
    width: u32,
    height: u32,
    /// The same for the same picture.
    hash: u64,
}

pub async fn frame(ctx: Ctx, asked: FrameParams) -> Result<Framed> {
    let quality = asked.quality.unwrap_or(60);
    if asked.max_width.is_some_and(|width| !WIDTHS.contains(&width)) {
        refuse!("device frame maxWidth must be an integer from {} to {}", WIDTHS.start(), WIDTHS.end());
    }
    if !QUALITIES.contains(&quality) {
        refuse!("device frame quality must be an integer from {} to {}", QUALITIES.start(), QUALITIES.end());
    }
    let target = ready(ctx, asked.thread_id, &asked.device_id)?;
    let picture = look(ctx.app, &target).await?;
    let wide = asked.max_width.unwrap_or(picture.width).min(picture.width);
    let framed = Framed {
        id: format!("{:x}.{wide}.{quality}", picture.hash),
        device_id: asked.device_id,
        width: picture.width,
        height: picture.height,
        at: Time::now(),
        base64: None,
        unchanged: None,
    };
    if asked.previous.as_ref() == Some(&framed.id) {
        return Ok(Framed { unchanged: Some(true), ..framed });
    }
    in_background(move || {
        let whole = image::load_from_memory_with_format(&picture.png, ImageFormat::Png)?.into_rgb8();
        let longest = u64::from(wide) * u64::from(picture.width.max(picture.height)) / u64::from(picture.width);
        let base64 = Some(jpeg(&fit(whole, longest as u32), quality)?);
        Ok(Framed { base64, ..framed })
    })
    .await
}

pub async fn screenshot(ctx: Ctx, asked: DeviceParams) -> Result<Shot> {
    let id = super::only(ctx, &asked)?;
    let target = ready(ctx, asked.thread_id, &id)?;
    touched(ctx.app, &id);
    let picture = look(ctx.app, &target).await?;
    let base64 = BASE64_STANDARD.encode(&picture.png);
    Ok(Shot { device_id: id, width: picture.width, height: picture.height, base64 })
}

/// Its screen may show something else from now on.
pub fn touched(app: &App, id: &MobileId) {
    if let Some(device) = app.mobiles.all.lock().known.get_mut(id) {
        device.touched += 1;
    }
}

/// What the screen shows now.
async fn look(app: &'static App, target: &Target) -> Result<Arc<Picture>> {
    let id = target.mobile.id.clone();
    let touched = app.mobiles.all.lock().known.get(&id).map_or(0, |device| device.touched);
    let find = async {
        let ran = match target.mobile.platform {
            Platform::Android => {
                let adb = sdk::driver(Platform::Android)?;
                run(&adb, &["-s", &target.serial, "exec-out", "screencap", "-p"], LIMIT).await
            }
            Platform::Ios => simulator(&sdk::driver(Platform::Ios)?, &target.serial).await?,
        };
        let size = PngDecoder::new(Cursor::new(&ran.out)).map(|picture| picture.dimensions());
        match size {
            Ok((width, height)) if ran.ok && width.max(height) <= LONGEST => {
                let mut hash = DefaultHasher::new();
                hash.write(&ran.out);
                Ok(Arc::new(Picture { png: ran.out, width, height, hash: hash.finish() }))
            }
            _ => {
                let why = if ran.ok || ran.why.is_empty() { "not a PNG" } else { &ran.why };
                refuse!(
                    { "says": "device-screen", "name": target.mobile.name, "why": why, "deviceId": id },
                    "the screen of {} could not be captured: {why}",
                    target.mobile.name
                )
            }
        }
    };
    app.mobiles.screens.keep((id.clone(), touched), SHARED, find).await
}

/// Xcode writes to a file and to nothing else. Nobody but this user reads it, and it does not stay.
async fn simulator(xcrun: &Path, id: &str) -> Result<Ran> {
    let folder = std::env::temp_dir().join(token::id::<30>("boite-simctl-"));
    host::private_folder(&folder)?;
    let file = folder.join("screen.png");
    let ran = run(xcrun, &["simctl", "io", id, "screenshot", "--type=png", &file.to_string_lossy()], LIMIT).await;
    let ran = if ran.ok { Ran { out: fs::read(&file).unwrap_or_default(), ..ran } } else { ran };
    fs::remove_dir_all(&folder)?;
    Ok(ran)
}

/// Touches a device, through its [film](film) when it plays: `adb` knows no drag, no wheel, no clipboard, and no letter
/// that is not on a keyboard of the United States.
pub async fn input(ctx: Ctx, asked: InputParams) -> Result<Sent> {
    let (app, act, id) = (ctx.app, asked.input, asked.device_id);
    act.check().or_else(|why| refuse!("{why}"))?;
    let target = ready(ctx, asked.thread_id, &id)?;
    if target.mobile.platform == Platform::Ios {
        let how = "drive them with xcrun simctl from the agent";
        refuse!(
            { "says": "device-ios", "how": how, "deviceId": id },
            "iOS Simulators are view-only in the Device panel; {how}"
        );
    }
    let via = if let Some(film) = film::playing(app, &id) {
        film.act(&act).await?;
        Via::Stream
    } else {
        let words = match words(&act, target.mobile.kind == Kind::Emulator) {
            Ok(words) => words,
            Err(Cannot::Turn) => {
                refuse!({ "says": "device-turn" }, "without the live stream, only an emulator rotates from the panel")
            }
            Err(Cannot::Send(what)) => {
                let how = films(app)?.err().unwrap_or_else(|| "show the device in the Device panel to start it".into());
                refuse!({ "deviceId": id }, "{what} needs the device's live stream (adb input cannot send it): {how}")
            }
        };
        let adb = sdk::driver(Platform::Android)?;
        let words: Vec<_> = ["-s", &target.serial].into_iter().chain(words.iter().map(String::as_str)).collect();
        let ran = run(&adb, &words, LIMIT).await;
        if !ran.ok {
            refuse!({ "deviceId": id }, "adb {} failed: {}", words[2..words.len().min(5)].join(" "), ran.why);
        }
        Via::Adb
    };
    touched(app, &id);
    Ok(Sent { ok: true, via })
}

/// What `adb` has no words for.
#[derive(Debug, PartialEq)]
enum Cannot {
    Send(&'static str),
    Turn,
}

fn words(act: &Act, is_emulator: bool) -> Result<Vec<String>, Cannot> {
    let input = |act: &str, rest: &[u32]| {
        let rest = rest.iter().map(ToString::to_string);
        ["shell", "input", act].map(String::from).into_iter().chain(rest).collect()
    };
    Ok(match act {
        Act::Tap(at) => input("tap", &[at.x, at.y]),
        Act::Swipe { from, to, duration_ms } => {
            input("swipe", &[from.x, from.y, to.x, to.y, duration_ms.unwrap_or(300)])
        }
        Act::Text { text } if film::is_plain(text) => {
            // The shell of the device reads the quotes, and `input` reads `%s` as a space.
            let quoted = text.replace('\'', r"'\''").replace(' ', "%s");
            let mut words = input("text", &[]);
            words.push(format!("'{quoted}'"));
            words
        }
        Act::Key { key: Key::Rotate } if is_emulator => vec!["emu".into(), "rotate".into()],
        Act::Key { key } => input("keyevent", &[code(*key).ok_or(Cannot::Turn)?]),
        Act::Text { .. } => return Err(Cannot::Send("text beyond printable ASCII")),
        Act::Touch { .. } => return Err(Cannot::Send("a touch")),
        Act::Scroll { .. } => return Err(Cannot::Send("a scroll")),
        Act::Clipboard { .. } => return Err(Cannot::Send("the device clipboard")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_is_told_what_it_knows() {
        let act = |json: &str| words(&serde_json::from_str(json).unwrap(), false).map(|words| words.join(" "));
        let text = |text: &str| act(&serde_json::json!({ "kind": "text", "text": text }).to_string());
        assert_eq!(text("it's ok; $HOME").unwrap(), r"shell input text 'it'\''s%sok;%s$HOME'");
        assert_eq!(text("é"), Err(Cannot::Send("text beyond printable ASCII")));
        assert_eq!(act(r#"{"kind":"key","key":"recents"}"#).unwrap(), "shell input keyevent 187");
        let swipe = r#"{"kind":"swipe","from":{"x":1,"y":2},"to":{"x":3,"y":4}}"#;
        assert_eq!(act(swipe).unwrap(), "shell input swipe 1 2 3 4 300");
        // A phone turns in the hand of its owner.
        assert_eq!(act(r#"{"kind":"key","key":"rotate"}"#), Err(Cannot::Turn));
        assert_eq!(act(r#"{"kind":"touch","action":"down","x":1,"y":2}"#), Err(Cannot::Send("a touch")));
    }
}
