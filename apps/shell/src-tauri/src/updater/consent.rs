//! Nightly is a choice the owner confirms, and nobody else follows it.
//!
//! `nightly-consent.json` records the confirmation of the card's Switch to
//! Nightly? dialog; picking Release removes it. When the updater starts and
//! the channel in force would be Nightly without that file, the channel
//! becomes Release and `moved-to-release.json` tells the window once, except
//! at the first start on an unused data directory, where installing a nightly
//! is the consent. Both sit
//! beside `update-channel.json`, whose format older builds still read.
//! docs/internals/updates.md#consent-to-nightly
use std::{io::Write as _, path::{Path, PathBuf}};
use serde::{Deserialize, Serialize};
use super::Track;

const CONSENT_FILE: &str = "nightly-consent.json";
const MOVED_FILE: &str = "moved-to-release.json";

#[derive(Serialize, Deserialize)]
struct Consent { at: String, version: String }

/// The move to Release, as the window shows it: when, from which build, and
/// whether the owner has seen the notice.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Moved { pub at: String, pub from: String, pub seen: bool }

/// The channel the updater starts on, and the error to show when the move
/// could not save the preference.
struct Settled { channel: Track, moved: Option<Moved>, error: Option<String> }

/// `2026-12-03T09:05:00Z`, UTC to the second, from milliseconds since 1970.
pub(super) fn iso_utc(unix_ms: u64) -> String {
    let secs = unix_ms / 1000;
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant's days-to-civil conversion, as `watchdog::dump_name`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Replaces `path` whole: a reader never sees half a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(temporary, path)
}

/// Whether the owner confirmed Nightly: the file parses and names a date and a build.
pub(super) fn consented(directory: &Path) -> bool {
    std::fs::read(directory.join(CONSENT_FILE)).ok()
        .and_then(|bytes| serde_json::from_slice::<Consent>(&bytes).ok())
        .is_some_and(|consent| !consent.at.is_empty() && !consent.version.is_empty())
}

/// Why a check of `channel` may not run: Nightly with no consent on disk and
/// none given with this check. A UI that skips the dialog, or an older window,
/// cannot move this app to Nightly.
pub(super) fn refusal(directory: &Path, channel: Track, consent: bool) -> Option<String> {
    (channel == Track::Nightly && !consent && !consented(directory)).then(|| format!(
        "Nightly needs your consent: choose Nightly in Settings, Machines and updates and confirm Switch to Nightly ({} is missing)",
        directory.join(CONSENT_FILE).display()))
}

/// Saves the channel a check follows: Nightly records the consent first,
/// Release removes it once the preference says Release.
pub(super) fn save_channel(directory: &Path, preference: &Path, channel: Track, version: &str, now_ms: u64) -> Result<(), String> {
    if channel == Track::Nightly && !consented(directory) {
        let consent = Consent { at: iso_utc(now_ms), version: version.into() };
        write_atomic(&directory.join(CONSENT_FILE), &serde_json::to_vec(&consent).unwrap())
            .map_err(|e| format!("Cannot record the consent to Nightly in {}: {e}", directory.join(CONSENT_FILE).display()))?;
    }
    write_atomic(preference, &serde_json::to_vec(&channel).unwrap()).map_err(|e| format!("Cannot save update channel: {e}"))?;
    if channel == Track::Stable {
        if let Err(e) = std::fs::remove_file(directory.join(CONSENT_FILE)) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(format!("Cannot remove the consent to Nightly {}: {e}", directory.join(CONSENT_FILE).display()));
            }
        }
    }
    Ok(())
}

pub(super) fn read_moved(directory: &Path) -> Option<Moved> {
    serde_json::from_slice(&std::fs::read(directory.join(MOVED_FILE)).ok()?).ok()
}

/// The marker with `seen` true; it stays, so a list of messages can show it as read.
pub(super) fn mark_seen(directory: &Path) -> Result<Option<Moved>, String> {
    let Some(mut moved) = read_moved(directory) else { return Ok(None) };
    if moved.seen { return Ok(Some(moved)); }
    moved.seen = true;
    write_atomic(&directory.join(MOVED_FILE), &serde_json::to_vec(&moved).unwrap())
        .map_err(|e| format!("Cannot save {}: {e}", directory.join(MOVED_FILE).display()))?;
    Ok(Some(moved))
}

/// A data directory no Boite has used yet: no channel preference, and no
/// journal, which the core creates at its first start, after this check.
fn first_start(directory: &Path, preference: &Path) -> bool {
    !preference.exists() && !directory.join("journal.db").exists()
}

/// The rule, applied at every start of an updatable app: a channel in force
/// that is Nightly without consent becomes Release. It needs no list of
/// versions: whichever nightly first starts with this code moves its owner.
/// The marker is written once and never replaced; a consent keeps Nightly.
fn settle(directory: &Path, preference: &Path, in_force: Track, version: &str, now_ms: u64) -> Settled {
    if in_force != Track::Nightly || consented(directory) {
        return Settled { channel: in_force, moved: read_moved(directory), error: None };
    }
    if first_start(directory, preference) {
        // Nobody else chose this nightly: its owner downloaded and installed it.
        let error = save_channel(directory, preference, Track::Nightly, version, now_ms).err();
        match &error {
            None => crate::shell_log::info("updater", "shell.update.consent-installed",
                format!("{version} starts for the first time on this data directory: installing a nightly is the consent to Nightly"),
                serde_json::json!({ "version": version })),
            Some(e) => crate::shell_log::warn("updater", "shell.update.consent-installed", e.clone(), serde_json::json!({ "version": version })),
        }
        return Settled { channel: Track::Nightly, moved: read_moved(directory), error };
    }
    let error = write_atomic(preference, &serde_json::to_vec(&Track::Stable).unwrap()).err()
        .map(|e| format!("{}: the move to Release could not be saved: {e}", preference.display()));
    let marker: PathBuf = directory.join(MOVED_FILE);
    let moved = Moved { at: iso_utc(now_ms), from: version.into(), seen: false };
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&marker)
        .and_then(|mut file| file.write_all(&serde_json::to_vec(&moved).unwrap()));
    let message = match &written {
        Ok(()) => format!("{version} followed Nightly without the owner's consent; it now follows Release"),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => format!("{version} followed Nightly without the owner's consent; it follows Release again"),
        Err(e) => format!("{version} now follows Release; {} could not be written: {e}", marker.display()),
    };
    crate::shell_log::info("updater", "shell.update.moved", message, serde_json::json!({ "from": version }));
    Settled { channel: Track::Stable, moved: read_moved(directory), error }
}

/// The channel an app starts on. Only an app that updates itself moves: Boite
/// Dev, debug builds and test shells follow no channel. A preference saved by
/// the move replaces an error reading the old one; a consent a first start
/// could not record is shown.
pub(super) fn start(supported: bool, directory: &Path, preference: &Path, in_force: Track, version: &str,
    error: &mut Option<String>) -> (Track, Option<Moved>) {
    if !supported { return (in_force, read_moved(directory)); }
    let settled = settle(directory, preference, in_force, version, crate::shell_log::unix_ms());
    if settled.channel != in_force || settled.error.is_some() { *error = settled.error; }
    (settled.channel, settled.moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    fn dir(name: &str) -> Dir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("boite-consent-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Dir(path)
    }
    const NIGHTLY: &str = "2.0.0-nightly.20261203.1";
    const NOW: u64 = 1_796_288_400_000;

    #[test]
    fn dates_are_iso_utc() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(NOW), "2026-12-03T09:00:00Z");
    }

    #[test]
    fn nightly_without_consent_moves_to_release_and_writes_the_marker_once() {
        let d = dir("move");
        let preference = d.0.join("update-channel.json");
        std::fs::write(&preference, "\"nightly\"").unwrap();
        let first = settle(&d.0, &preference, Track::Nightly, NIGHTLY, NOW);
        assert_eq!(first.channel, Track::Stable);
        assert!(first.error.is_none());
        assert_eq!(std::fs::read_to_string(&preference).unwrap(), "\"stable\"");
        let marker = Moved { at: "2026-12-03T09:00:00Z".into(), from: NIGHTLY.into(), seen: false };
        assert_eq!(first.moved, Some(marker.clone()));
        let written = std::fs::read(d.0.join(MOVED_FILE)).unwrap();

        // The second start reads Release: nothing moves, the marker is the same bytes.
        let second = settle(&d.0, &preference, Track::Stable, "2.0.0-nightly.20261204.1", NOW + 86_400_000);
        assert_eq!((second.channel, second.moved), (Track::Stable, Some(marker)));
        assert_eq!(std::fs::read(d.0.join(MOVED_FILE)).unwrap(), written);

        // Even a Nightly in force again without consent never replaces it.
        let again = settle(&d.0, &preference, Track::Nightly, "2.0.0-nightly.20261205.1", NOW + 2 * 86_400_000);
        assert_eq!(again.channel, Track::Stable);
        assert_eq!(std::fs::read(d.0.join(MOVED_FILE)).unwrap(), written);
    }

    #[test]
    fn a_first_start_of_a_nightly_is_its_consent() {
        let d = dir("fresh");
        let preference = d.0.join("update-channel.json");
        let settled = settle(&d.0, &preference, Track::Nightly, NIGHTLY, NOW);
        assert_eq!((settled.channel, settled.moved, settled.error), (Track::Nightly, None, None));
        assert!(consented(&d.0));
        assert!(!d.0.join(MOVED_FILE).exists());
        assert_eq!(std::fs::read_to_string(&preference).unwrap(), "\"nightly\"");
        assert_eq!(refusal(&d.0, Track::Nightly, false), None);
        // The core then opens its journal: later starts keep Nightly through the consent.
        std::fs::write(d.0.join("journal.db"), []).unwrap();
        let later = settle(&d.0, &preference, Track::Nightly, "2.1.0-nightly.20261209.1", NOW + 86_400_000);
        assert_eq!(later.channel, Track::Nightly);
    }

    #[test]
    fn a_first_start_that_cannot_record_the_consent_says_so() {
        let d = dir("unwritable");
        // A directory where the consent file goes: the rename onto it fails.
        std::fs::create_dir_all(d.0.join(CONSENT_FILE).join("x")).unwrap();
        let preference = d.0.join("update-channel.json");
        let mut error = None;
        let (channel, _) = start(true, &d.0, &preference, Track::Nightly, NIGHTLY, &mut error);
        assert_eq!(channel, Track::Nightly);
        assert!(error.is_some_and(|e| e.contains(CONSENT_FILE)));
    }

    #[test]
    fn a_nightly_used_before_without_a_preference_still_moves() {
        // An install from before the rule: its journal exists, no channel was ever chosen.
        let d = dir("used");
        std::fs::write(d.0.join("journal.db"), []).unwrap();
        let preference = d.0.join("update-channel.json");
        let settled = settle(&d.0, &preference, Track::Nightly, NIGHTLY, NOW);
        assert_eq!(settled.channel, Track::Stable);
        assert!(!consented(&d.0));
        assert!(d.0.join(MOVED_FILE).exists());
    }

    #[test]
    fn a_consent_keeps_nightly_and_writes_no_marker() {
        let d = dir("consent");
        let preference = d.0.join("update-channel.json");
        save_channel(&d.0, &preference, Track::Nightly, NIGHTLY, NOW).unwrap();
        assert!(consented(&d.0));
        let consent: serde_json::Value = serde_json::from_slice(&std::fs::read(d.0.join(CONSENT_FILE)).unwrap()).unwrap();
        assert_eq!(consent, serde_json::json!({ "at": "2026-12-03T09:00:00Z", "version": NIGHTLY }));
        let settled = settle(&d.0, &preference, Track::Nightly, NIGHTLY, NOW);
        assert_eq!((settled.channel, settled.moved), (Track::Nightly, None));
        assert!(!d.0.join(MOVED_FILE).exists());
        assert_eq!(std::fs::read_to_string(&preference).unwrap(), "\"nightly\"");
    }

    #[test]
    fn an_owner_moved_to_release_who_confirms_nightly_is_never_moved_again() {
        use crate::updater::AppUpdater;
        let d = dir("return");
        let preference = d.0.join("update-channel.json");
        std::fs::write(&preference, "\"nightly\"").unwrap();
        assert_eq!(AppUpdater::new(NIGHTLY.into(), d.0.clone(), true).snapshot.lock().unwrap().channel, Track::Stable);
        let marker = std::fs::read(d.0.join(MOVED_FILE)).unwrap();

        // The owner confirms Switch to Nightly, on the nightly that moved them or on the Release it led to.
        save_channel(&d.0, &preference, Track::Nightly, "2.0.1", NOW).unwrap();
        for version in [NIGHTLY, "2.0.1", "2.0.1-nightly.20261205.1", "2.1.0-nightly.20270102.3"] {
            let started = AppUpdater::new(version.into(), d.0.clone(), true);
            assert_eq!(started.snapshot.lock().unwrap().channel, Track::Nightly, "{version}");
            assert_eq!(std::fs::read_to_string(&preference).unwrap(), "\"nightly\"", "{version}");
            assert_eq!(std::fs::read(d.0.join(MOVED_FILE)).unwrap(), marker, "{version}");
            assert_eq!(refusal(&d.0, Track::Nightly, false), None, "{version}");
        }
    }

    #[test]
    fn an_invalid_consent_does_not_count() {
        let d = dir("invalid");
        std::fs::write(d.0.join(CONSENT_FILE), "{\"at\":\"\"}").unwrap();
        std::fs::write(d.0.join("journal.db"), []).unwrap();
        assert!(!consented(&d.0));
        let preference = d.0.join("update-channel.json");
        assert_eq!(settle(&d.0, &preference, Track::Nightly, NIGHTLY, NOW).channel, Track::Stable);
    }

    #[test]
    fn a_nightly_check_without_consent_is_refused_and_records_nothing() {
        let d = dir("refusal");
        let error = refusal(&d.0, Track::Nightly, false).unwrap();
        assert!(error.contains("Nightly needs your consent"), "{error}");
        assert!(error.contains(CONSENT_FILE), "{error}");
        assert!(!d.0.join(CONSENT_FILE).exists());
        assert_eq!(refusal(&d.0, Track::Stable, false), None);
        assert_eq!(refusal(&d.0, Track::Nightly, true), None);
        save_channel(&d.0, &d.0.join("update-channel.json"), Track::Nightly, NIGHTLY, NOW).unwrap();
        // Recorded once, the later automatic checks of Nightly need no argument.
        assert_eq!(refusal(&d.0, Track::Nightly, false), None);
    }

    #[test]
    fn picking_release_removes_the_consent() {
        let d = dir("release");
        let preference = d.0.join("update-channel.json");
        save_channel(&d.0, &preference, Track::Nightly, NIGHTLY, NOW).unwrap();
        save_channel(&d.0, &preference, Track::Stable, NIGHTLY, NOW).unwrap();
        assert!(!d.0.join(CONSENT_FILE).exists());
        assert_eq!(std::fs::read_to_string(&preference).unwrap(), "\"stable\"");
        assert!(refusal(&d.0, Track::Nightly, false).is_some());
        // Without a file to remove, Release still saves.
        save_channel(&d.0, &preference, Track::Stable, NIGHTLY, NOW).unwrap();
    }

    #[test]
    fn the_notice_is_marked_seen_and_the_marker_stays() {
        let d = dir("seen");
        assert_eq!(mark_seen(&d.0).unwrap(), None);
        std::fs::write(d.0.join("journal.db"), []).unwrap();
        let preference = d.0.join("update-channel.json");
        settle(&d.0, &preference, Track::Nightly, NIGHTLY, NOW);
        let seen = mark_seen(&d.0).unwrap().unwrap();
        assert!(seen.seen);
        assert_eq!(read_moved(&d.0), Some(seen));
    }

    #[test]
    fn a_nightly_without_consent_starts_on_release_and_tells_the_window() {
        use crate::updater::AppUpdater;
        let d = dir("start");
        let preference = d.0.join("update-channel.json");
        // Boite Dev and test shells are not updatable: nothing moves there.
        let dev = AppUpdater::new(NIGHTLY.into(), d.0.clone(), false);
        assert_eq!(dev.snapshot.lock().unwrap().channel, Track::Nightly);
        assert!(!preference.exists());
        std::fs::write(&preference, "invalid json").unwrap();
        let release = AppUpdater::new("2.0.0".into(), d.0.clone(), true);
        assert_eq!(release.snapshot.lock().unwrap().channel, Track::Stable);
        assert!(!d.0.join(MOVED_FILE).exists());

        let state = AppUpdater::new(NIGHTLY.into(), d.0.clone(), true);
        let snapshot = serde_json::to_value(state.snapshot.lock().unwrap().clone()).unwrap();
        assert_eq!(snapshot["channel"], "stable");
        assert_eq!(snapshot["phase"], "idle");
        assert_eq!(snapshot["movedToRelease"]["from"], NIGHTLY);
        assert_eq!(snapshot["movedToRelease"]["seen"], false);
        assert_eq!(std::fs::read_to_string(&preference).unwrap(), "\"stable\"");

        save_channel(&d.0, &preference, Track::Nightly, NIGHTLY, NOW).unwrap();
        let confirmed = AppUpdater::new(NIGHTLY.into(), d.0.clone(), true);
        assert_eq!(confirmed.snapshot.lock().unwrap().channel, Track::Nightly);
    }
}
