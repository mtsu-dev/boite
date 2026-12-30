//! The tools of Android and of Xcode on this machine, and what they say. They tell nothing by themselves: whoever
//! wants to know runs one.

use crate::{
    error::{Result, refuse},
    order, words,
};
use api::mobiles::{HERE, Kind, Missing, Mobile, MobileId, Platform, Running, Support};
use futures_util::future::join_all;
use host::{SIMULATORS, android_sdk, locate, locate_on};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    env,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;

/// How long a command has.
pub const LIMIT: Duration = Duration::from_secs(15);
/// What is said of one that takes longer.
pub const LATE: &str = "timed out";
/// How much is told of what a tool complains about.
const TOLD: usize = 400;

/// What a command said.
pub struct Ran {
    pub ok: bool,
    /// `None` when it was ended, or never ran.
    pub code: Option<i32>,
    pub out: Vec<u8>,
    /// What it complained of, else all it said.
    pub why: String,
}

impl Ran {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
}

/// Runs a tool to its end. One that cannot be started complains like one that fails.
pub async fn run(tool: &Path, args: &[&str], limit: Duration) -> Ran {
    let mut command = Command::new(tool);
    // The tools of Xcode came since this core started without them.
    if let Some((name, None)) = host::hushed() {
        command.env_remove(name);
    }
    command.args(args);
    let said = match host::capture(command, &[], limit, usize::MAX, || {}).await {
        Ok(said) => said,
        Err(error) => return Ran { ok: false, code: None, out: vec![], why: format!("{error:#}") },
    };
    let Some(status) = said.status else { return Ran { ok: false, code: None, out: said.stdout, why: LATE.into() } };
    let complaint = if said.stderr.trim_ascii().is_empty() { &said.stdout } else { &said.stderr };
    let why = words::end(String::from_utf8_lossy(complaint).trim(), TOLD);
    Ran { ok: status.success(), code: status.code(), out: said.stdout, why }
}

/// The tools of Android.
pub struct Android {
    pub adb: PathBuf,
    /// Without it, there are only the phones that are plugged in and the emulators that somebody else started.
    pub emulator: Option<PathBuf>,
}

/// What this machine can do with Android, and with what.
pub fn android() -> (Support, Option<Android>) {
    let set = |name| env::var_os(name).filter(|path| !path.is_empty()).map(PathBuf::from);
    let named = set("ANDROID_HOME").or_else(|| set("ANDROID_SDK_ROOT"));
    let beside = || Some(locate("adb")?.parent()?.parent()?.to_path_buf());
    android_in(named, || android_sdk().into_iter().chain(beside()).collect())
}

/// A folder that somebody named is the only one that is looked at.
fn android_in(named: Option<PathBuf>, usual: impl FnOnce() -> Vec<PathBuf>) -> (Support, Option<Android>) {
    let without = |missing, reason| (support(Platform::Android, false, Some((missing, reason))), None);
    let places = named.clone().map_or_else(usual, |named| vec![named]);
    let Some(root) = places.into_iter().find(|place| place.is_dir()) else {
        let what =
            "Android SDK was not found. Install it with Android Studio or set ANDROID_HOME to your SDK directory.";
        let gone = named.map(|named| format!(" {} does not exist.", named.display())).unwrap_or_default();
        return without(Missing::Sdk, format!("{what}{gone}"));
    };
    let Some(adb) = locate_on("adb", root.join("platform-tools").as_os_str()) else {
        let reason = format!("Android SDK Platform-Tools are missing from {}.", root.display());
        return without(Missing::PlatformTools, reason);
    };
    let emulator = locate_on("emulator", root.join("emulator").as_os_str());
    let missing = emulator.is_none().then(|| {
        let what = "only connected phones and running emulators are listed.";
        (Missing::Emulator, format!("Android Emulator is missing from {}; {what}", root.display()))
    });
    (support(Platform::Android, true, missing), Some(Android { adb, emulator }))
}

/// What this machine can do with the simulators of Xcode, and with what.
pub fn xcode() -> (Support, Option<PathBuf>) {
    let xcrun = if SIMULATORS { locate("xcrun").filter(|_| host::has_tools()) } else { None };
    let missing = match &xcrun {
        Some(_) => None,
        None if SIMULATORS => Some((Missing::Xcode, "Xcode command line tools were not found.".into())),
        None => Some((Missing::Mac, "iOS Simulators need macOS with Xcode.".into())),
    };
    (support(Platform::Ios, xcrun.is_some(), missing), xcrun)
}

fn support(platform: Platform, available: bool, missing: Option<(Missing, String)>) -> Support {
    let (missing, reason) = missing.unzip();
    Support { platform, available, reason, missing }
}

/// The tool that drives the devices of a platform.
pub fn driver(platform: Platform) -> Result<PathBuf> {
    let (support, tool) = match platform {
        Platform::Android => {
            let (support, tools) = android();
            (support, tools.map(|tools| tools.adb))
        }
        Platform::Ios => xcode(),
    };
    match tool {
        Some(tool) => Ok(tool),
        None => refuse!("{}", support.reason.unwrap_or_default()),
    }
}

/// A device that a tool named. Boite does nothing to any other.
pub struct Found {
    pub mobile: Mobile,
    /// What its tool takes to mean it. An emulator has none until it runs.
    pub serial: Option<String>,
}

/// What this machine can do, and the devices it has.
pub async fn list() -> (Vec<Support>, Vec<Found>) {
    let ((android, tools), (ios, xcrun)) = (android(), xcode());
    let phones = async {
        match &tools {
            Some(tools) => phones(tools).await,
            None => vec![],
        }
    };
    let simulators = async {
        match &xcrun {
            Some(xcrun) => simulators(&run(xcrun, &["simctl", "list", "devices", "-j"], LIMIT).await.text()),
            None => vec![],
        }
    };
    let (mut all, simulators) = tokio::join!(phones, simulators);
    all.extend(simulators);
    (vec![android, ios], all)
}

async fn phones(tools: &Android) -> Vec<Found> {
    let emulators = async {
        match &tools.emulator {
            Some(emulator) => run(emulator, &["-list-avds"], LIMIT).await.text(),
            None => String::new(),
        }
    };
    let (attached, emulators) = tokio::join!(run(&tools.adb, &["devices", "-l"], LIMIT), emulators);
    let phone = async |(serial, model): (String, Option<String>)| {
        let emulated = emulated(&tools.adb, &serial).await;
        let name = emulated.as_ref().or(model.as_ref()).unwrap_or(&serial).replace('_', " ");
        let kind = if is_emulator(&serial) { Kind::Emulator } else { Kind::Physical };
        let id = emulated.as_ref().unwrap_or(&serial).parse().ok()?;
        Some(Found { mobile: mobile(id, Platform::Android, name, kind, Running::Running), serial: Some(serial) })
    };
    let mut all: Vec<_> = join_all(attached_in(&attached.text()).map(phone)).await.into_iter().flatten().collect();
    for name in emulators.lines().map(str::trim).filter(|line| is_emulator_name(line)) {
        if let Ok(id) = name.parse::<MobileId>()
            && all.iter().all(|one| one.mobile.id != id)
        {
            let name = name.replace('_', " ");
            let mobile = mobile(id, Platform::Android, name, Kind::Emulator, Running::Stopped);
            all.push(Found { mobile, serial: None });
        }
    }
    order::by_key(&mut all, |one| one.mobile.name.to_lowercase());
    all
}

fn mobile(id: MobileId, platform: Platform, name: String, kind: Kind, state: Running) -> Mobile {
    Mobile { id, host_id: HERE.into(), platform, name, kind, state, runtime: None }
}

/// The serial number of the emulator that runs by this name.
pub async fn serial_of(adb: &Path, id: &MobileId) -> Option<String> {
    let attached = run(adb, &["devices"], LIMIT).await.text();
    for (serial, _) in attached_in(&attached) {
        if emulated(adb, &serial).await.as_deref() == Some(id.as_str()) {
            return Some(serial);
        }
    }
    None
}

fn is_emulator(serial: &str) -> bool {
    serial.starts_with("emulator-")
}

/// The name of the emulator that has this serial number.
async fn emulated(adb: &Path, serial: &str) -> Option<String> {
    if !is_emulator(serial) {
        return None;
    }
    let said = run(adb, &["-s", serial, "emu", "avd", "name"], LIMIT).await.text();
    // The name, then `OK`.
    let name = said.lines().map(str::trim).find(|line| !line.is_empty() && *line != "OK");
    name.filter(|name| is_emulator_name(name)).map(String::from)
}

/// The tools print lines of a log among the names.
fn is_emulator_name(line: &str) -> bool {
    !line.is_empty() && line.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// The devices that answer, each with its model, in what `adb devices -l` says: `serial<tab>state key:value ...`.
fn attached_in(said: &str) -> impl Iterator<Item = (String, Option<String>)> {
    let lines = said.lines().map(str::trim);
    let devices = lines.filter(|line| !line.starts_with("List of devices") && !line.starts_with('*'));
    devices.filter_map(|line| {
        let mut words = line.split_whitespace();
        let serial = words.next().filter(|_| words.next() == Some("device"))?;
        let model = words.find_map(|word| word.strip_prefix("model:")).filter(|model| !model.is_empty());
        Some((serial.into(), model.map(String::from)))
    })
}

/// The iPhones and iPads of `simctl list devices -j`.
fn simulators(said: &str) -> Vec<Found> {
    #[derive(Deserialize)]
    struct Said {
        devices: BTreeMap<String, Vec<Simulator>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Simulator {
        udid: MobileId,
        name: String,
        #[serde(default)]
        state: String,
        is_available: Option<bool>,
    }
    let all = serde_json::from_str::<Said>(said).map(|said| said.devices).unwrap_or_default();
    let of = |(runtime, all): (String, Vec<Simulator>)| {
        // `com.apple.CoreSimulator.SimRuntime.iOS-18-2`
        let version = runtime.split_once("SimRuntime.iOS-").map(|(_, version)| version.replace('-', "."));
        let known = all.into_iter().filter(|one| one.is_available != Some(false));
        let found = known.filter_map(move |one| {
            let state = match &*one.state {
                "Booted" => Running::Running,
                "Booting" => Running::Booting,
                _ => Running::Stopped,
            };
            let serial = Some(one.udid.to_string());
            let mobile = mobile(one.udid, Platform::Ios, one.name, Kind::Simulator, state);
            Some(Found { mobile: Mobile { runtime: Some(format!("iOS {}", version.as_ref()?)), ..mobile }, serial })
        });
        found.collect::<Vec<_>>()
    };
    all.into_iter().flat_map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_the_devices_that_answer_are_kept() {
        let said = "* daemon started successfully\nList of devices attached\n\
            emulator-5554          device product:sdk model:sdk_gphone64 device:emu64xa transport_id:1\n\
            R58M12345              device usb:1-1 product:x model:Galaxy_S23 device:y\r\n\
            0a388e93               unauthorized usb:1-2\nemulator-5556 offline\n\n";
        let found: Vec<_> = attached_in(said).collect();
        let expected = [("emulator-5554", "sdk_gphone64"), ("R58M12345", "Galaxy_S23")];
        assert_eq!(found, expected.map(|(serial, model)| (serial.into(), Some(model.into()))));
        assert!(is_emulator_name("Pixel_8_API_35") && !is_emulator_name("INFO    | Storing crashdata in: /tmp"));
    }

    #[test]
    fn a_simulator_of_an_iphone_has_its_system() {
        let said = r#"{"devices":{
            "com.apple.CoreSimulator.SimRuntime.iOS-18-2":[
                {"udid":"AAAA-1","name":"iPhone 16","state":"Booted","isAvailable":true},
                {"udid":"AAAA-2","name":"iPhone 15","state":"Shutdown","isAvailable":false}],
            "com.apple.CoreSimulator.SimRuntime.watchOS-11-2":[{"udid":"W","name":"Watch","state":"Shutdown"}]}}"#;
        let [one] = &simulators(said)[..] else { panic!("one iPhone can be used") };
        let Mobile { id, name, state, runtime, .. } = &one.mobile;
        assert_eq!((id.as_str(), &**name, *state), ("AAAA-1", "iPhone 16", Running::Running));
        assert_eq!(runtime.as_deref(), Some("iOS 18.2"));
        assert!(simulators("xcrun: error: unable to find utility").is_empty());
    }

    #[test]
    fn what_is_missing_is_said() {
        let folder = env::temp_dir().join(format!("boite-sdk-{}", std::process::id()));
        let look =
            |named: Option<&str>| android_in(named.map(PathBuf::from), || vec!["/no/such".into(), folder.clone()]);
        let missing = |named| look(named).0.missing;
        assert_eq!(missing(None), Some(Missing::Sdk));
        // A folder that somebody named is not looked for elsewhere.
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(missing(None), Some(Missing::PlatformTools));
        let (support, tools) = look(Some("/no/sdk"));
        assert!(tools.is_none() && support.reason.unwrap().ends_with(" /no/sdk does not exist."));
        let tool = |name: &str| {
            let path = folder.join(name).with_extension(env::consts::EXE_EXTENSION);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            host::make_program(&path).unwrap();
        };
        tool("platform-tools/adb");
        // The phones that are plugged in need no emulator.
        let (support, tools) = look(None);
        assert!(support.available && support.missing == Some(Missing::Emulator) && tools.unwrap().emulator.is_none());
        tool("emulator/emulator");
        assert!(look(None).0.reason.is_none());
        fs::remove_dir_all(folder).unwrap();
    }
}
