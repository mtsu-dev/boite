//! The phones and tablets of this machine, plugged in or emulated, for the agent that has to see its app run there. The
//! person watches in the Device panel, and touches what the agent does. Those paired with Boite are
//! [elsewhere](crate::devices).
//!
//! The [tools](sdk) of Android and Xcode do the work, and nothing is done to a device they did not name. What a
//! conversation shows is in memory only: a device goes on without Boite, and the next core finds it where it was.

mod boot;
mod film;
mod scrcpy;
mod screen;
mod sdk;

use crate::{
    App,
    error::{Result, log, refuse},
    router::{Ctx, Routes, in_turn},
    server::machine_name,
    settings::{experiments, settings},
    shared::Shared,
    store::Tx,
};
use api::{
    Audience::Watchers,
    ThreadId, Time,
    mobiles::{
        Changed, Clipboard, Close, CloseParams, Closed, DeviceParams, Frame, HERE, Host, Input, List, Listed, MOST,
        Mobile, MobileId, Open, OpenParams, Opened, Platform, Readiness, Running, Screenshot, Sessions, Shown, Shows,
        Stream, Support,
    },
    threads::{Thread, ThreadParams},
};
use boot::Boot;
use parking_lot::Mutex;
use sdk::Found;
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub struct Mobiles {
    all: Mutex<All>,
    /// What is on a screen, for as long as several look.
    screens: Shared<(MobileId, u64), Arc<screen::Picture>>,
}

#[derive(Default)]
struct All {
    /// What each conversation shows, in the order it was opened.
    shown: HashMap<ThreadId, Vec<(MobileId, Time)>>,
    /// Every device that was opened, until it is powered off: one that is shown nowhere still starts.
    known: HashMap<MobileId, Device>,
}

struct Device {
    mobile: Mobile,
    boot: Boot,
    /// The emulator, when Boite started it.
    child: Option<host::ChildId>,
    /// How often it was touched: what its screen showed before is not what it shows now.
    touched: u64,
    film: Option<Arc<film::Film>>,
}

/// A device that is ready.
#[derive(Clone)]
struct Target {
    mobile: Mobile,
    serial: String,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(list);
    routes.call::<Open, _>(open);
    routes.call::<Sessions, _>(sessions);
    routes.call::<Frame, _>(screen::frame);
    routes.call::<Screenshot, _>(screen::screenshot);
    routes.call::<Input, _>(|ctx, asked| in_turn(screen::input(ctx, asked)));
    routes.call::<Stream, _>(film::play);
    routes.call::<Clipboard, _>(film::clipboard);
    routes.call::<Close, _>(close);
}

/// A conversation is put away. Its devices go on, as those of a person would.
pub fn close_all(tx: &mut Tx, thread: ThreadId) {
    let had = tx.app.mobiles.all.lock().shown.remove(&thread).unwrap_or_default();
    if had.is_empty() {
        return;
    }
    for (id, _) in had {
        left(tx, &id);
    }
    tell(tx, thread);
}

/// The owner wants no films any more.
pub fn stop_films(app: &App) {
    app.mobiles.all.lock().known.values_mut().for_each(Device::stop_film);
}

impl All {
    fn shown(&self, thread: ThreadId) -> Vec<Shown> {
        let shown = self.shown.get(&thread).into_iter().flatten();
        shown.filter_map(|(id, at)| Some(self.known.get(id)?.shown(*at))).collect()
    }

    fn shows(&self, thread: ThreadId, id: &MobileId) -> bool {
        self.shown.get(&thread).is_some_and(|all| all.iter().any(|(shown, _)| shown == id))
    }
}

impl Device {
    fn new(mobile: Mobile, boot: Boot) -> Self {
        Self { mobile, boot, child: None, touched: 0, film: None }
    }

    fn shown(&self, opened_at: Time) -> Shown {
        let (state, error) = match &self.boot {
            Boot::Going { .. } => (Readiness::Booting, None),
            Boot::Done(_) => (Readiness::Ready, None),
            Boot::Failed(why) => (Readiness::Failed, Some(why.clone())),
        };
        let Mobile { id, host_id, platform, name, .. } = self.mobile.clone();
        let input = platform == Platform::Android;
        Shown { device_id: id, host_id, platform, name, state, error, input, opened_at }
    }

    fn stop_film(&mut self) {
        if let Some(film) = self.film.take() {
            film.stop();
        }
    }
}

/// Says what a conversation shows now.
fn tell(tx: &mut Tx, thread_id: ThreadId) {
    let sessions = tx.app.mobiles.all.lock().shown(thread_id);
    tx.emit(&Changed { thread_id, sessions });
}

/// Says it to all that show a device.
fn tell_all(tx: &mut Tx, id: &MobileId) {
    let all = tx.app.mobiles.all.lock();
    let threads: Vec<_> = all.shown.keys().copied().filter(|thread| all.shows(*thread, id)).collect();
    drop(all);
    threads.into_iter().for_each(|thread| tell(tx, thread));
}

/// A conversation does not show a device any more. Nobody films what nobody sees.
fn left(tx: &Tx, id: &MobileId) {
    let mut all = tx.app.mobiles.all.lock();
    if !all.shown.values().flatten().any(|(shown, _)| shown == id)
        && let Some(device) = all.known.get_mut(id)
    {
        device.stop_film();
    }
}

/// A device is only shown in a conversation that is open, to whoever follows it.
fn check(ctx: Ctx, thread_id: ThreadId) -> Result<()> {
    if ctx.app.read(|view| view.get::<Thread>(thread_id))?.archived {
        refuse!({ "threadId": thread_id }, "the Device panel needs an active conversation");
    }
    if ctx.caller.is_guest() && !ctx.app.hub.lock().watches(ctx.client, Watchers(thread_id)) {
        refuse!({ "threadId": thread_id }, "subscribe to the conversation before using its Device panel");
    }
    Ok(())
}

fn check_host(host: Option<&str>) -> Result<()> {
    match host {
        None | Some(HERE) => Ok(()),
        Some(other) => {
            let other: String = other.chars().take(80).collect();
            refuse!("unknown device host {other}; this machine's host is {HERE}")
        }
    }
}

/// The device that a request means, once it is ready.
fn ready(ctx: Ctx, thread: ThreadId, id: &MobileId) -> Result<Target> {
    check(ctx, thread)?;
    let all = ctx.app.mobiles.all.lock();
    let Some(device) = all.known.get(id).filter(|_| all.shows(thread, id)) else {
        refuse!(
            { "says": "device-closed", "id": id, "deviceId": id },
            "{id} is not open in this conversation; open it first"
        );
    };
    match &device.boot {
        Boot::Done(serial) => Ok(Target { mobile: device.mobile.clone(), serial: serial.clone() }),
        Boot::Going { .. } => {
            refuse!(
                { "says": "device-starting", "name": device.mobile.name, "deviceId": id },
                "{} is still starting",
                device.mobile.name
            )
        }
        Boot::Failed(why) => refuse!({ "deviceId": id }, "{why}"),
    }
}

/// The device that is named, or the only one that the conversation shows.
fn only(ctx: Ctx, asked: &DeviceParams) -> Result<MobileId> {
    check(ctx, asked.thread_id)?;
    check_host(asked.host_id.as_deref())?;
    let shown = ctx.app.mobiles.all.lock().shown(asked.thread_id);
    let ids: Vec<_> = shown.into_iter().map(|shown| shown.device_id).collect();
    match (&asked.device_id, &ids[..]) {
        (Some(id), _) if ids.contains(id) => Ok(id.clone()),
        (Some(id), _) => {
            refuse!({ "says": "device-closed", "id": id, "deviceId": id }, "{id} is not open in this conversation")
        }
        (None, [id]) => Ok(id.clone()),
        (None, []) => {
            refuse!({ "says": "device-none", "threadId": asked.thread_id }, "no device is open in this conversation")
        }
        (None, ids) => {
            refuse!({ "threadId": asked.thread_id }, "several devices are open; name one: {}", names(ids))
        }
    }
}

fn names(ids: &[MobileId]) -> String {
    ids.iter().map(MobileId::as_str).collect::<Vec<_>>().join(", ")
}

/// Whether devices may play as a film, and what to do about it when they may not.
fn films(app: &'static App) -> Result<Result<(), String>> {
    if app.read(|view| settings(view))?.device_stream {
        return Ok(Ok(()));
    }
    Ok(Err(if experiments::has("device-stream") {
        "the live stream is off: the owner turns it on in Settings > Experiments, or an agent asks with `boite \
         settings request deviceStream true --why \"...\"`"
            .into()
    } else {
        "the live stream is an experiment, which this build of Boite does not have".into()
    }))
}

async fn list(ctx: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Listed> {
    check(ctx, thread_id)?;
    let live_stream = films(ctx.app)?.is_ok();
    let (platforms, found) = sdk::list().await;
    let all = ctx.app.mobiles.all.lock();
    let is_starting = |id: &MobileId| all.known.get(id).is_some_and(|device| matches!(device.boot, Boot::Going { .. }));
    let devices = found.into_iter().map(|Found { mut mobile, .. }| {
        if mobile.state == Running::Stopped && is_starting(&mobile.id) {
            mobile.state = Running::Booting;
        }
        mobile
    });
    let hosts = vec![Host { id: HERE.into(), name: machine_name(), platforms }];
    Ok(Listed { hosts, devices: devices.collect(), sessions: all.shown(thread_id), live_stream })
}

async fn sessions(ctx: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Shows> {
    check(ctx, thread_id)?;
    let all = ctx.app.mobiles.all.lock();
    let sessions = all.shown(thread_id);
    if ctx.caller.is_guest() {
        return Ok(Shows { sessions, control: None });
    }
    let control = |shown: &Shown| {
        let Boot::Done(serial) = &all.known.get(&shown.device_id)?.boot else { return None };
        let command = match shown.platform {
            Platform::Android => {
                let adb = sdk::driver(Platform::Android).ok()?;
                vec![adb.to_string_lossy().into_owned(), "-s".into(), serial.clone()]
            }
            Platform::Ios => vec!["xcrun".into(), "simctl".into()],
        };
        Some((shown.device_id.clone(), command))
    };
    let control = Some(sessions.iter().filter_map(control).collect());
    Ok(Shows { sessions, control })
}

async fn open(ctx: Ctx, asked: OpenParams) -> Result<Opened> {
    let (app, thread) = (ctx.app, asked.thread_id);
    check(ctx, thread)?;
    check_host(asked.host_id.as_deref())?;
    let (platforms, found) = sdk::list().await;
    let found = choose(&platforms, found, &asked)?;
    let id = found.mobile.id.clone();
    // The conversation may have been put away meanwhile.
    check(ctx, thread)?;
    app.write(|tx| {
        let mut all = app.mobiles.all.lock();
        if !all.shows(thread, &id) {
            let shown = all.shown.entry(thread).or_default();
            if shown.len() >= MOST {
                refuse!(
                    { "says": "devices-full", "max": MOST, "threadId": thread },
                    "a conversation shows at most {MOST} devices; close one first"
                );
            }
            shown.push((id.clone(), Time::now()));
        }
        let is_up = match all.known.get(&id).map(|device| &device.boot) {
            Some(Boot::Going { .. }) => true,
            // One that somebody else ended starts again.
            Some(Boot::Done(serial)) => found.mobile.state == Running::Running && found.serial.as_ref() == Some(serial),
            Some(Boot::Failed(_)) | None => false,
        };
        if !is_up {
            log!(Info, "{thread}: starts the device {id}");
            boot::start(app, thread, &mut all, found);
        }
        drop(all);
        tell_all(tx, &id);
        let shown = app.mobiles.all.lock().shown(thread);
        let session = shown.into_iter().find(|shown| shown.device_id == id);
        Ok(Opened { session: session.ok_or_else(|| anyhow::anyhow!("{id} was just opened"))? })
    })
}

/// The device that is named, or the only one that can be meant.
fn choose(platforms: &[Support], mut found: Vec<Found>, asked: &OpenParams) -> Result<Found> {
    let is_wanted = |platform: Platform| asked.platform.is_none_or(|wanted| wanted == platform);
    found.retain(|one| is_wanted(one.mobile.platform));
    if let Some(id) = &asked.device_id {
        let Some(one) = found.into_iter().find(|one| one.mobile.id == *id) else {
            refuse!({ "deviceId": id }, "no device {id} on this machine; `boite device list` names the ones it has");
        };
        return Ok(one);
    }
    if found.iter().any(|one| one.mobile.state == Running::Running) {
        found.retain(|one| one.mobile.state == Running::Running);
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => {
            let of = platforms.iter().filter(|support| is_wanted(support.platform));
            let reasons: Vec<_> = of.filter_map(|support| support.reason.as_deref()).collect();
            let none = ["No simulators or emulators were found on this machine."];
            refuse!("{}", if reasons.is_empty() { &none[..] } else { &reasons }.join(" "))
        }
        _ => {
            let ids: Vec<_> = found.into_iter().map(|one| one.mobile.id).collect();
            refuse!("several devices are available; name one: {}", names(&ids))
        }
    }
}

async fn close(ctx: Ctx, asked: CloseParams) -> Result<Closed> {
    let (app, thread) = (ctx.app, asked.which.thread_id);
    let id = only(ctx, &asked.which)?;
    let is_off = asked.shutdown == Some(true);
    if is_off {
        boot::shut_down(app, &id).await?;
    }
    log!(Info, "{thread}: {} the device {id}", if is_off { "powered off" } else { "closed" });
    app.write(|tx| {
        let mut all = app.mobiles.all.lock();
        let threads: Vec<_> = all.shown.keys().copied().filter(|other| is_off || *other == thread).collect();
        let had: Vec<_> = threads.into_iter().filter(|thread| all.shows(*thread, &id)).collect();
        for thread in &had {
            all.shown.entry(*thread).or_default().retain(|(shown, _)| *shown != id);
        }
        if is_off && let Some(device) = all.known.remove(&id) {
            boot::end(app, device);
        }
        drop(all);
        left(tx, &id);
        had.into_iter().for_each(|thread| tell(tx, thread));
        Ok(Closed { closed: vec![id] })
    })
}
