//! `boite device`: an agent opens an emulator, a simulator or a phone, looks at it and touches it, while the person
//! watches the same screen in the Device panel.

use crate::{
    boite::{Boite, Said},
    desktop,
};
use anyhow::{Context, Result, bail, ensure};
use api::{
    mobiles::{
        Act, Close, CloseParams, DeviceParams, Input, InputParams, Key, Kind, List, MobileId, Open, OpenParams,
        Platform, Point, Readiness, Screenshot, Sessions, Shown, Via,
    },
    threads::ThreadParams,
};
use base64::prelude::{BASE64_STANDARD as BASE64, Engine};
use serde_json::json;
use std::{
    fs::File,
    io::Write as _,
    path::{MAIN_SEPARATOR, absolute},
    time::{Duration, Instant},
};
use tokio::time::sleep;

pub const HELP: &str = include_str!("device/help.txt");

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// How long a device may take to start, unless `--timeout` says otherwise, and how often it is asked about.
const PATIENCE: u64 = 200;
const EACH: Duration = Duration::from_secs(1);

/// How an agent asks the owner for the live stream, on a build that has it.
const REQUEST: &str = "boite settings request deviceStream true --why \"<what the live stream is for>\"";

pub fn help() -> String {
    if boite_core::has_experiment("device-stream") {
        return format!("{HELP}The live stream is off by default; to ask the owner for it: {REQUEST}\n");
    }
    HELP.into()
}

pub async fn list(boite: Boite) -> Result<Said> {
    match boite.args.words.first().map(String::as_str) {
        None | Some("list") => boite.no_more_than(1)?,
        Some(action) => bail!("device: unknown action {action}; boite device help lists them"),
    }
    let list = boite.call::<List>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = vec![];
    for host in &list.hosts {
        lines.push(format!("host {} ({})", host.id, host.name));
        for support in &host.platforms {
            let is = if support.available { "available" } else { "unavailable" };
            let why = support.reason.as_ref().map(|why| format!(" - {why}")).unwrap_or_default();
            lines.push(format!("  {}: {is}{why}", support.platform.word()));
        }
    }
    if list.devices.is_empty() {
        lines.push("devices: none. No simulators or emulators were found on this machine.".into());
    }
    lines.extend(list.devices.iter().map(|device| {
        let runtime = device.runtime.as_ref().map(|runtime| format!(", {runtime}")).unwrap_or_default();
        let (platform, kind, state) = (device.platform.word(), device.kind.word(), device.state.word());
        format!("{} {platform} {kind} {state} ({}{runtime})", device.id, device.name)
    }));
    let open: Vec<_> =
        list.sessions.iter().map(|shown| format!("{} ({})", shown.device_id, shown.state.word())).collect();
    lines.push(format!("open here: {}", if open.is_empty() { "none".into() } else { open.join(", ") }));
    let has_phone = list.devices.iter().any(|one| one.platform == Platform::Android && one.kind == Kind::Physical);
    if has_phone && !list.live_stream && boite_core::has_experiment("device-stream") {
        let hint = "hint: the live stream is off, so a phone gets screenshots and adb input only; to ask for it";
        lines.push(format!("{hint}: {REQUEST}"));
    }
    Said::new(lines, &list)
}

pub async fn open(boite: Boite) -> Result<Said> {
    let thread_id = boite.thread()?;
    let device_id = named(&boite, 0)?;
    let platform = match boite.args.text("--platform") {
        None => None,
        Some("android") => Some(Platform::Android),
        Some("ios") => Some(Platform::Ios),
        Some(_) => bail!("device open --platform expects android or ios"),
    };
    let patience = boite.args.value("--timeout")?.unwrap_or(PATIENCE);
    let mut shown = boite.call::<Open>(OpenParams { thread_id, device_id, host_id: None, platform }).await?.session;
    let until = Instant::now() + Duration::from_secs(patience);
    let control = loop {
        let mut shows = boite.call::<Sessions>(ThreadParams { thread_id }).await?;
        let Some(now) = shows.sessions.iter().find(|now| now.device_id == shown.device_id) else {
            bail!("{} was closed while it started", shown.name);
        };
        shown = now.clone();
        if shown.state != Readiness::Booting {
            break shows.control.as_mut().and_then(|all| all.remove(&shown.device_id));
        }
        let name = &shown.name;
        ensure!(
            Instant::now() < until,
            "{name} is still starting after {patience} seconds; boite device list shows its state"
        );
        sleep(EACH).await;
    };
    if shown.state == Readiness::Failed {
        bail!("{} failed to start: {}", shown.name, shown.error.as_deref().unwrap_or("no reason given"));
    }
    let mut lines = vec![line(&shown), "shown: in the Device panel of this conversation".into()];
    if let Some(command) = &control {
        let (id, drive) = (&shown.device_id, command.iter().map(|part| quoted(part)).collect::<Vec<_>>().join(" "));
        lines.push(format!("control: {drive}"));
        lines.push(match shown.platform {
            Platform::Android => format!(
                "  e.g. {drive} shell uiautomator dump /dev/tty, {drive} shell am start -n <package>/<activity>, \
                 {drive} install <app.apk>"
            ),
            Platform::Ios => format!(
                "  e.g. {drive} launch {id} <bundle-id>, {drive} openurl {id} <url>, {drive} install {id} <app>"
            ),
        });
    }
    Said::new(lines, &json!({ "session": shown, "control": control }))
}

fn line(shown: &Shown) -> String {
    let view_only = if shown.input { "" } else { ", view-only" };
    format!("{} {} {} ({}{view_only})", shown.device_id, shown.platform.word(), shown.state.word(), shown.name)
}

pub async fn screenshot(boite: Boite) -> Result<Said> {
    let params = DeviceParams { thread_id: boite.thread()?, device_id: named(&boite, 0)?, host_id: None };
    let shot = boite.call::<Screenshot>(params).await?;
    let bytes = BASE64.decode(&shot.base64)?;
    ensure!(bytes.starts_with(PNG), "the device returned a non-PNG screenshot");
    let name = String::from_utf8_lossy(&api::random::<16>("boite-device-")).into_owned() + ".png";
    let path = absolute(boite.args.text("--output").unwrap_or(&name))?;
    let mut file = File::create_new(&path).with_context(|| path.display().to_string())?;
    file.write_all(&bytes)?;
    let lines = [format!("path: {}", path.display()), format!("size: {}x{} pixels", shot.width, shot.height)];
    let (id, width, height) = (&shot.device_id, shot.width, shot.height);
    let value = json!({ "deviceId": id, "path": path, "width": width, "height": height, "bytes": bytes.len() });
    Said::new(lines, &value)
}

pub async fn tap(boite: Boite) -> Result<Said> {
    let at = Point { x: pixel(&boite, 0, "tap x")?, y: pixel(&boite, 1, "tap y")? };
    let id = named(&boite, 2)?;
    send(&boite, id, Act::Tap(at)).await
}

pub async fn swipe(boite: Boite) -> Result<Said> {
    let side = |index| pixel(&boite, index, "swipe");
    let (from, to) = (Point { x: side(0)?, y: side(1)? }, Point { x: side(2)?, y: side(3)? });
    // No device is called a number that short: serial numbers have eight digits at least.
    let time = boite.args.words.get(4).filter(|text| text.len() < 6).and_then(|text| text.parse().ok());
    let id = named(&boite, if time.is_some() { 5 } else { 4 })?;
    send(&boite, id, Act::Swipe { from, to, duration_ms: time }).await
}

pub async fn text(boite: Boite) -> Result<Said> {
    let text = boite.word(0, "a text")?.into();
    let id = named(&boite, 1)?;
    send(&boite, id, Act::Text { text }).await
}

pub async fn key(boite: Boite) -> Result<Said> {
    let name = boite.word(0, "a key")?;
    let Ok(key) = serde_json::from_value::<Key>(json!(name)) else {
        let keys = HELP.lines().find_map(|line| line.trim().strip_prefix("key ")?.split(' ').next());
        bail!("device key must be one of {}", keys.unwrap_or_default().replace('|', ", "));
    };
    let id = named(&boite, 1)?;
    send(&boite, id, Act::Key { key }).await
}

async fn send(boite: &Boite, id: Option<MobileId>, input: Act) -> Result<Said> {
    input.check().map_err(anyhow::Error::msg)?;
    let thread_id = boite.thread()?;
    let device_id = match id {
        Some(id) => id,
        None => only(boite.call::<Sessions>(ThreadParams { thread_id }).await?.sessions)?,
    };
    let does = input.word();
    let sent = boite.call::<Input>(InputParams { thread_id, device_id: device_id.clone(), input }).await?;
    let how = if sent.via == Via::Stream { " (live stream)" } else { "" };
    let value = json!({ "ok": true, "deviceId": device_id, "via": sent.via });
    Said::new([format!("ok: {does} on {device_id}{how}")], &value)
}

fn only(mut open: Vec<Shown>) -> Result<MobileId> {
    match open.len() {
        0 => bail!("no device is open in this conversation; run boite device open"),
        1 => Ok(open.remove(0).device_id),
        _ => {
            let ids: Vec<_> = open.iter().map(|shown| shown.device_id.as_str()).collect();
            bail!("several devices are open; name one: {}", ids.join(", "))
        }
    }
}

pub async fn close(boite: Boite) -> Result<Said> {
    let which = DeviceParams { thread_id: boite.thread()?, device_id: named(&boite, 0)?, host_id: None };
    let shutdown = boite.args.has("--shutdown").then_some(true);
    let answer = boite.call::<Close>(CloseParams { which, shutdown }).await?;
    let ids: Vec<_> = answer.closed.iter().map(MobileId::as_str).collect();
    let off = if shutdown.is_some() { " (powered off)" } else { "" };
    Said::new([format!("closed: {}{off}", ids.join(", "))], &answer)
}

/// The device that the last word names, if there is one there.
fn named(boite: &Boite, index: usize) -> Result<Option<MobileId>> {
    boite.no_more_than(index + 1)?;
    boite.args.words.get(index).map(|id| id.parse().map_err(anyhow::Error::msg)).transpose()
}

fn pixel(boite: &Boite, index: usize, what: &str) -> Result<u32> {
    let side = boite.args.words.get(index).and_then(|side| side.parse().ok());
    side.with_context(|| format!("device {what} needs a whole number of screen pixels"))
}

/// As the shell of the agent reads it back.
fn quoted(part: &str) -> String {
    match (MAIN_SEPARATOR, part.contains(' ')) {
        ('/', _) => desktop::quoted(part),
        (_, true) => format!("\"{part}\""),
        (_, false) => part.into(),
    }
}
