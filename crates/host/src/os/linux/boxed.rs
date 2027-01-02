//! The agents that BoiteOS runs in a box of their own.
//!
//! What Boite starts for one only hands it over, and passes on what both sides say. The agent itself is started by the
//! system: nothing but the words of its command says whose it is.

use crate::os::unix::family::Process;
use rustix::process::Pid;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{Mutex, PoisonError},
};

/// A process, by its number and by when it started.
type Key = (i32, u64);

/// Whose agent each is that was found, for two of a folder can have the same command.
static HANDED: Mutex<BTreeMap<Key, Key>> = Mutex::new(BTreeMap::new());

fn key(process: &Process) -> Key {
    (process.pid.as_raw_pid(), process.born)
}

/// The agent that this process handed over, once it is there. Only the system can end it.
pub fn handed(leader: Pid, born: u64, all: &[Process]) -> Option<Process> {
    let ours = (leader.as_raw_pid(), born);
    let known = |theirs: &Key| all.iter().find(|process| key(process) == *theirs);
    let mut handed = HANDED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(agent) = handed.get(&ours).and_then(known) {
        return Some(*agent);
    }
    let said = words(leader);
    let (program, rest) = said.split_once("\0agent\0exec\0")?;
    // One with an account of its own has that named first.
    let command = rest.strip_prefix("--\0").or_else(|| Some(rest.split_once("\0--\0")?.1))?;
    if program.rsplit('/').next() != Some("os") {
        return None;
    }
    let folder = fs::read_link(format!("/proc/{leader}/cwd")).ok()?;
    handed.retain(|_, theirs| known(theirs).is_some());
    let is_it = |process: &&Process| {
        process.born >= born
            && !handed.values().any(|theirs| *theirs == key(process))
            && runs(&words(process.pid), command, &folder)
    };
    let agent = all.iter().filter(is_it).min_by_key(|process| process.born)?;
    handed.insert(ours, key(agent));
    Some(*agent)
}

/// The words a process was started with, each with a zero behind it.
fn words(pid: Pid) -> String {
    String::from_utf8_lossy(&fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default()).into_owned()
}

/// Whether these are the words of the system for a command in this folder.
fn runs(said: &str, command: &str, folder: &Path) -> bool {
    let Some((how, what)) = said.split_once("\0--\0") else { return false };
    let mut how = how.split('\0').skip(1);
    what == command
        && how.next() == Some("thread-enter")
        && how.skip_while(|word| *word != "--cwd").nth(1).is_some_and(|cwd| Path::new(cwd) == folder)
}

#[cfg(test)]
mod tests {
    use crate::os::{Group, Table, Usage};
    use std::{fs, path::Path, process::Stdio, time::Duration};
    use tokio::{
        process::{Child, Command},
        time::{sleep, timeout},
    };

    /// A shell that runs the script which is named after its first word, and has the others for nothing.
    fn shell(folder: &Path, words: &[&str]) -> Command {
        let mut command = Command::new("sh");
        command.arg0("os").args(words).current_dir(folder).stdin(Stdio::piped()).kill_on_drop(true);
        command
    }

    #[tokio::test]
    async fn an_agent_in_a_box_counts_for_what_handed_it_over() {
        let folder = std::env::temp_dir().join(format!("boite-boxed-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let folder = crate::real(folder).unwrap();
        // Each waits until nobody holds its input any more.
        fs::write(folder.join("agent"), "read end").unwrap();
        fs::write(folder.join("thread-enter"), "sh -c 'read end; :'; :").unwrap();
        let boxed = |cwd: &Path| -> Child {
            let cwd = cwd.to_str().unwrap();
            let words = ["thread-enter", "box", "--agent", "--cwd", cwd, "--", "claude", "--model", "opus"];
            shell(&folder, &words).spawn().unwrap()
        };
        let hands = |own: &[&str]| {
            let words = [&["agent", "exec"], own, &["--", "claude", "--model", "opus"]].concat();
            Group::spawn(&mut shell(&folder, &words), None)
        };
        let count = |group: &Group| {
            let table = Table::read();
            let Usage { processes, memory, .. } = group.usage(&table).unwrap();
            (processes, memory, group.inside(&table).len())
        };

        let _older = boxed(&folder);
        // The system counts starts in hundredths of a second.
        sleep(Duration::from_millis(50)).await;
        let (_one, first) = hands(&[]).unwrap();
        let _elsewhere = boxed(Path::new("/"));
        let (processes, alone, _) = count(&first);
        assert_eq!(processes, 1, "neither the one before it nor the one of another folder is its own");
        let (_two, second) = hands(&["--home", "/a", "--scratch", "/b"]).unwrap();
        let _agents = [boxed(&folder), boxed(&folder)];
        let all = async {
            while [&first, &second].iter().any(|group| count(group).0 != 3) {
                sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(Duration::from_secs(20), all).await.expect("each has an agent, and what that one started");
        let (_, memory, inside) = count(&first);
        assert!(memory > alone, "{memory} {alone}");
        assert_eq!(inside, 1, "nothing here can end the others");
        fs::remove_dir_all(folder).unwrap();
    }
}
