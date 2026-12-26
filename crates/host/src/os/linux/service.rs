//! A service of the person takes all that is in its group with it when it stops or starts again, whatever session they
//! are in. What has to outlive one runs in a service of its own.

use std::{
    env, fs,
    os::unix::process::ExitStatusExt,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

/// What the system says to one service alone.
const OWN: [&str; 7] =
    ["CREDENTIALS_", "INVOCATION_", "JOURNAL_", "LISTEN_", "MEMORY_PRESSURE_", "NOTIFY_", "WATCHDOG_"];

/// What starts the program that is named after it out of the service this process is in, if it is in one: with all that
/// this one was told, and with the limits of that service.
pub fn apart() -> Option<Command> {
    let groups = fs::read_to_string("/proc/self/cgroup").ok()?;
    let own = service(&groups)?;
    let mut asks = Command::new("systemctl");
    asks.args(["--user", "show", own, "--property=MemoryHigh,MemoryMax,CPUWeight"]).stderr(Stdio::null());
    let limits = String::from_utf8(asks.output().ok()?.stdout).ok()?;
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let mut starts = Command::new("systemd-run");
    starts.args(["--user", "--quiet", "--collect", "--same-dir", &format!("--unit=boite-host-{since}")]);
    // One process that the system ends for its memory is no reason to end all agents.
    starts.arg("--property=OOMPolicy=continue");
    // With the machine both go down: that one first, which ends the agents itself and says so.
    starts.arg(format!("--property=Before={own}"));
    let is_limit = |line: &&str| line.split_once('=').is_some_and(|(_, most)| most.parse::<u64>().is_ok());
    starts.args(limits.lines().filter(is_limit).map(|limit| format!("--property={limit}")));
    let is_name = |name: &String| name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_');
    let is_shared = |name: &String| !OWN.iter().any(|own| name.starts_with(own));
    let names = env::vars_os().filter_map(|(name, _)| name.into_string().ok()).filter(is_name).filter(is_shared);
    // Without the values, which others would read among its words.
    starts.args(names.map(|name| format!("--setenv={name}"))).arg("--");
    Some(starts)
}

/// Whether somebody stops the service this process is in, which hears the same as one that starts again.
pub fn is_stopped() -> bool {
    let jobs = |groups: String| {
        let mut asks = Command::new("systemctl");
        asks.args(["--user", "list-jobs", "--plain", "--no-legend", service(&groups)?]).stderr(Stdio::null());
        // It is in the service too, and may be ended with it before it has said a word.
        let said = (0..5).find_map(|_| asks.output().ok().filter(|said| said.status.signal().is_none()))?;
        String::from_utf8(said.stdout).ok()
    };
    fs::read_to_string("/proc/self/cgroup").ok().and_then(jobs).is_some_and(|jobs| is_stop(&jobs))
}

/// Whether the job of a service is to stop it: its number, its name, what it does and how far it is.
fn is_stop(jobs: &str) -> bool {
    jobs.lines().any(|job| job.split_whitespace().nth(2) == Some("stop"))
}

/// The service of the person that these groups are in, which may have groups of its own below it. One of the system has
/// no such person to ask.
fn service(groups: &str) -> Option<&str> {
    unit(groups).filter(|unit| unit.ends_with(".service"))
}

/// The same, or the scope a desktop gave the program that was started there.
pub fn unit(groups: &str) -> Option<&str> {
    let mut parts = groups.lines().find_map(|line| line.strip_prefix("0::"))?.split('/');
    parts.find(|part| part.starts_with("user@") && part.ends_with(".service"))?;
    let unit = parts.find(|part| !part.ends_with(".slice"))?;
    [".service", ".scope"].iter().any(|kind| unit.ends_with(kind)).then_some(unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_service_of_the_person_is_left() {
        let person = "0::/user.slice/user-1000.slice/user@1000.service";
        let is = |unit: &str| service(&format!("{person}{unit}\n")).map(String::from);
        assert_eq!(is("/app.slice/boite-app.service").as_deref(), Some("boite-app.service"));
        assert_eq!(is("/app.slice/app-boite@4f1c.service").as_deref(), Some("app-boite@4f1c.service"));
        assert_eq!(is("/app.slice/app-boite.slice/boite.service/core").as_deref(), Some("boite.service"));
        assert_eq!(is("/app.slice/app-gnome-boite-77.scope"), None);
        assert_eq!(unit(&format!("{person}/app.slice/app-gnome-boite-77.scope\n")), Some("app-gnome-boite-77.scope"));
        assert_eq!(unit("0::/user.slice/user-1000.slice/session-2.scope\n"), None);
        assert_eq!(is("/app.slice/tmux.scope/made-up.service"), None);
        assert_eq!(is(""), None);
        assert_eq!(service("0::/system.slice/boite.service\n"), None);
        assert_eq!(service("0::/\n"), None);
    }

    #[test]
    fn a_service_that_starts_again_is_not_stopped() {
        assert!(is_stop("  412 boite.service stop running\n"));
        assert!(!is_stop("412 boite.service restart running\n"));
        assert!(!is_stop(""));
    }
}
