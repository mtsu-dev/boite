//! A device from the moment it is asked for until it answers, and its end.

use super::{All, Device, sdk, tell_all};
use crate::{
    App,
    error::{Result, log, refuse},
    words,
};
use api::{
    ThreadId,
    mobiles::{Kind, Mobile, MobileId, Platform, Running},
};
use host::{Child, Host, Output, Spec};
use sdk::{Found, LATE, LIMIT, run, serial_of};
use std::{collections::hash_map::Entry, future::pending, path::Path, time::Duration};
use tokio::{
    sync::oneshot,
    task::{self, AbortHandle},
    time::sleep,
};

/// How long a device has to start. An emulator that never ran takes a minute or two.
const PATIENCE: Duration = Duration::from_secs(180);
/// How often a device that starts is asked how far it is: `adb` tells nobody.
const OFTEN: Duration = Duration::from_secs(1);
/// How long an emulator has to save itself.
const GRACE: Duration = Duration::from_secs(10);

/// How far a device is.
pub enum Boot {
    Going {
        /// What its tool calls it, once it is there.
        serial: Option<String>,
        task: AbortHandle,
    },
    Done(String),
    Failed(String),
}

/// Starts a device, or makes sure that it is up. Every conversation that shows it waits for the same.
pub fn start(app: &'static App, thread: ThreadId, all: &mut All, Found { mobile, serial }: Found) {
    // The one who waits for the lock of `all` finds this task in it.
    let task = host::task::spawn(settle(app, thread, mobile.clone(), serial.clone())).abort_handle();
    let boot = Boot::Going { serial, task };
    match all.known.entry(mobile.id.clone()) {
        Entry::Occupied(mut known) => {
            let known = known.get_mut();
            known.stop_film();
            (known.mobile, known.boot) = (mobile, boot);
        }
        Entry::Vacant(new) => drop(new.insert(Device::new(mobile, boot))),
    }
}

async fn settle(app: &'static App, thread: ThreadId, mobile: Mobile, serial: Option<String>) {
    let started = match mobile.platform {
        Platform::Android => android(app, thread, &mobile, serial).await,
        Platform::Ios => ios(&mobile).await,
    };
    let done = app.write(|tx| {
        let mut all = app.mobiles.all.lock();
        let is_ours =
            |device: &&mut Device| matches!(&device.boot, Boot::Going { task, .. } if task.id() == task::id());
        // It was powered off meanwhile, and may even start again.
        let Some(device) = all.known.get_mut(&mobile.id).filter(is_ours) else { return Ok(()) };
        device.boot = match started {
            Ok(serial) => Boot::Done(serial),
            Err(error) => {
                let why = error.problem().message;
                log!("the device {} did not start: {why}", mobile.id);
                device.child.take().into_iter().for_each(|child| app.host.kill(child, GRACE));
                Boot::Failed(words::start(&why, 600))
            }
        };
        drop(all);
        tell_all(tx, &mobile.id);
        Ok(())
    });
    if let Err(error) = done {
        log!("a device that started is not told of: {error:?}");
    }
}

/// Gives the serial number it answers to.
async fn android(app: &'static App, thread: ThreadId, mobile: &Mobile, mut serial: Option<String>) -> Result<String> {
    let adb = sdk::driver(Platform::Android)?;
    let ended = match serial {
        Some(_) => None,
        None => Some(launch(app, thread, &mobile.id)?),
    };
    let look = async {
        loop {
            if serial.is_none() {
                serial = serial_of(&adb, &mobile.id).await;
                seen(app, &mobile.id, serial.as_ref());
            }
            if let Some(serial) = &serial {
                let asked = ["-s", serial, "shell", "getprop", "sys.boot_completed"];
                if run(&adb, &asked, LIMIT).await.text().trim() == "1" {
                    return serial.clone();
                }
            }
            sleep(OFTEN).await;
        }
    };
    let ended = async {
        match ended {
            Some(ended) => match ended.await {
                // One that `adb` sees goes on, whatever became of the program that started it.
                Ok(why) if !is_seen(app, &mobile.id) => why,
                _ => pending().await,
            },
            None => pending().await,
        }
    };
    tokio::select! {
        serial = look => Ok(serial),
        why = ended => refuse!("{why}"),
        () = sleep(PATIENCE) => refuse!("{}", late(mobile)),
    }
}

fn late(mobile: &Mobile) -> String {
    format!("{} did not finish booting within {} seconds", mobile.name, PATIENCE.as_secs())
}

/// `adb` has it: from here on it can be powered off.
fn seen(app: &App, id: &MobileId, serial: Option<&String>) {
    if let Some(Device { boot: Boot::Going { serial: known, .. }, .. }) = app.mobiles.all.lock().known.get_mut(id) {
        *known = serial.cloned();
    }
}

fn is_seen(app: &App, id: &MobileId) -> bool {
    app.mobiles.all.lock().known.get(id).is_some_and(|device| device.serial().is_some())
}

impl Device {
    fn serial(&self) -> Option<&String> {
        match &self.boot {
            Boot::Going { serial, .. } => serial.as_ref(),
            Boot::Done(serial) => Some(serial),
            Boot::Failed(_) => None,
        }
    }
}

/// Starts an emulator. What comes back is why it ended, if it does.
fn launch(app: &'static App, thread: ThreadId, id: &MobileId) -> Result<oneshot::Receiver<String>> {
    let (support, tools) = sdk::android();
    let Some(emulator) = tools.and_then(|tools| tools.emulator) else {
        refuse!("{}", support.reason.unwrap_or_default());
    };
    let args = ["-avd", id.as_str(), "-no-boot-anim"].map(String::from).to_vec();
    let path = |path: &Path| path.to_string_lossy().into_owned();
    // It is looked at in Boite: its own window stays behind, and is not heard.
    let agent = Some(thread.to_string());
    let spec = Spec { program: path(&emulator), args, cwd: path(&app.dir), agent, ..Spec::default() };
    let child = Host::new_child()?;
    if let Some(device) = app.mobiles.all.lock().known.get_mut(id) {
        device.child = Some(child);
    }
    let (tells, ended) = oneshot::channel();
    let child = app.host.spawn(child, spec);
    host::task::spawn(async move { tells.send(follow(child).await) });
    Ok(ended)
}

/// Hears an emulator for as long as it runs, for it writes a log all the time. Gives why it ended.
async fn follow(mut child: Child) -> String {
    let mut said = String::new();
    loop {
        match child.next().await {
            Output::Started { .. } => {}
            Output::Wrote { at, bytes, .. } => child.ack(at + bytes.len() as u64),
            Output::Errors(bytes) => said = words::end(&(said + &String::from_utf8_lossy(&bytes)), 400),
            Output::Exited(exit) => {
                child.forget();
                let code = exit.code.or(exit.signal.map(|signal| 128 + signal)).unwrap_or(-1);
                let said = if said.trim().is_empty() { String::new() } else { format!(": {}", said.trim()) };
                return format!("the emulator exited with code {code}{said}");
            }
            Output::Lost(why) => return format!("the emulator did not start: {why}"),
        }
    }
}

async fn ios(mobile: &Mobile) -> Result<String> {
    let (xcrun, id) = (sdk::driver(Platform::Ios)?, mobile.id.as_str());
    if mobile.state != Running::Running {
        let ran = run(&xcrun, &["simctl", "boot", id], LIMIT).await;
        if !ran.ok && !ran.why.contains("current state: Booted") {
            refuse!("xcrun simctl boot failed: {}", ran.why);
        }
    }
    let ran = run(&xcrun, &["simctl", "bootstatus", id], PATIENCE).await;
    match (ran.ok, &*ran.why) {
        (true, _) => Ok(id.into()),
        (_, LATE) => refuse!("{}", late(mobile)),
        (_, why) => refuse!("xcrun simctl bootstatus failed: {why}"),
    }
}

/// Powers a device off, if there is something to power off.
pub async fn shut_down(app: &App, id: &MobileId) -> Result<()> {
    let known = |what: fn(&Device) -> bool| app.mobiles.all.lock().known.get(id).is_some_and(what);
    let is_starting = || known(|device| matches!(device.boot, Boot::Going { .. }));
    if known(|device| device.mobile.kind == Kind::Physical) {
        refuse!(
            { "says": "device-phone", "deviceId": id },
            "a connected phone is not powered off from Boite; close it without shutdown"
        );
    }
    let found = app.mobiles.all.lock().known.get(id).map(|device| (device.mobile.clone(), device.serial().cloned()));
    let Some((mobile, Some(serial))) = found else { return Ok(()) };
    let tool = sdk::driver(mobile.platform)?;
    let was_starting = is_starting();
    let ran = match mobile.platform {
        Platform::Android => run(&tool, &["-s", &serial, "emu", "kill"], LIMIT).await,
        Platform::Ios => run(&tool, &["simctl", "shutdown", &serial], LIMIT).await,
    };
    // Off is what was asked for. But one that starts may do so right after it said that.
    let was_off = ran.why.contains("Unable to shutdown device in current state: Shutdown");
    if !ran.ok && (!was_off || was_starting || is_starting()) {
        refuse!(
            { "says": "device-off", "name": mobile.name, "why": ran.why, "deviceId": id },
            "powering {} off failed: {}",
            mobile.name, ran.why
        );
    }
    Ok(())
}

/// Lets go of a device that is off. An emulator that heard so leaves by itself, once it has saved itself.
pub fn end(app: &'static App, mut device: Device) {
    device.stop_film();
    if let Boot::Going { task, .. } = &device.boot {
        task.abort();
    }
    let has_heard = device.serial().is_some();
    let Some(child) = device.child else { return };
    host::task::spawn(async move {
        if has_heard {
            sleep(GRACE).await;
        }
        app.host.kill(child, GRACE);
    });
}
