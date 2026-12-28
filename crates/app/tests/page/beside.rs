//! The program that draws the pages on Linux, which goes with the window however that ends.

use std::{
    collections::HashMap,
    env, fs,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Said to a second one of this test, which is a window that is killed.
const ONE: &str = "BOITE_TEST_WINDOW";
const LONG: Duration = Duration::from_secs(10);

pub fn is_one() -> bool {
    env::var_os(ONE).is_some()
}

/// Those that this program started, those that they did, and what each is called.
pub fn below(first: u32) -> Vec<(u32, String)> {
    let mut all = HashMap::<u32, Vec<(u32, String)>>::new();
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let Some(id) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        let Ok(said) = fs::read_to_string(entry.path().join("stat")) else { continue };
        let (Some(from), Some(to)) = (said.find('('), said.rfind(')')) else { continue };
        let mut rest = said[to + 2..].split(' ');
        if rest.next() == Some("Z") {
            continue;
        }
        let parent = rest.next().unwrap().parse().unwrap();
        all.entry(parent).or_default().push((id, said[from + 1..to].into()));
    }
    let (mut found, mut next) = (Vec::new(), vec![first]);
    while let Some(one) = next.pop() {
        for (id, name) in all.remove(&one).unwrap_or_default() {
            next.push(id);
            found.push((id, name));
        }
    }
    found
}

pub fn goes_with_its_window() {
    let since = Instant::now();
    while !below(std::process::id()).is_empty() {
        assert!(since.elapsed() < LONG, "no page is left, and the program is still there");
        thread::sleep(Duration::from_millis(5));
    }
    let mut window = Command::new(env::current_exe().unwrap()).env(ONE, "1").stdout(Stdio::piped()).spawn().unwrap();
    let mut said = BufReader::new(window.stdout.take().unwrap()).lines();
    assert!(said.any(|line| line.unwrap().contains("ok after")), "it never opened a page");
    let family = below(window.id());
    println!("a window with a page has {family:?}");
    assert!(family.len() > 2, "the program and what WebKit starts");
    // One of WebKit that hangs would else keep the window from hearing that the program ended.
    let open = |id: u32| fs::read_dir(format!("/proc/{id}/fd")).unwrap().flatten();
    let ways: Vec<_> = open(window.id()).filter_map(|entry| fs::read_link(entry.path()).ok()).collect();
    for (id, name) in family.iter().filter(|(_, name)| name != "boite-page") {
        let says = fs::read_link(format!("/proc/{id}/fd/1")).unwrap();
        assert!(!ways.contains(&says), "{name} has the way of the program to the window, {says:?}");
    }
    window.kill().unwrap();
    window.wait().unwrap();
    let since = Instant::now();
    while family
        .iter()
        .any(|(id, name)| fs::read_to_string(format!("/proc/{id}/comm")).is_ok_and(|now| now.trim() == name))
    {
        assert!(since.elapsed() < LONG, "some of {family:?} outlived the window");
        thread::sleep(Duration::from_millis(5));
    }
    println!("ok after {} ms: all of them went with the window that was killed", since.elapsed().as_millis());
}
