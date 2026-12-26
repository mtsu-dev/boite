//! The servers of an agent on BoiteOS. What it starts runs in a network of its own, and this core and its browser
//! outside of it: `http://localhost:5173/` is a port of this machine there, where nobody answers. A proxy of the machine
//! reaches the server of the agent as `http://<port>.<thread>.<project>.localhost:8070/`, so that is what such an
//! address becomes in the browser of a conversation whose agent told the two names.

use super::living;
use crate::{App, Caller};
use api::{
    ThreadId,
    browser::{Action, BoiteosThread, Wait},
};
use regex::Regex;
use std::sync::LazyLock;

const PROXY: u16 = 8070;
/// What follows the port stays as it was written, so an address that is none is still refused as one.
static HERE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^http://(?:localhost|127\.0\.0\.1|\[::1\]):([0-9]{1,5})(?:[/?#]|$)").expect("written here")
});

/// Keeps where an agent says it runs, until its conversation is put away. Not every call says it, and one that does not
/// changes nothing. Names that are none take those before them away.
pub fn learn(app: &'static App, caller: Caller, thread: ThreadId, said: Option<BoiteosThread>) {
    let (Caller::Agent(_), Some(said)) = (caller, said) else { return };
    let names = names(&said).filter(|names| {
        app.browsers.boxes.lock().insert(thread, names.clone());
        // One put away since its agent asked has forgotten already, and nothing would forget these.
        living(app, thread).is_ok()
    });
    if names.is_none() {
        app.browsers.boxes.lock().remove(&thread);
    }
}

/// An address as the agent of the conversation means it.
pub fn meant(app: &App, thread: ThreadId, url: String) -> String {
    let Some(of) = app.browsers.boxes.lock().get(&thread).cloned() else { return url };
    let own = app.url.rsplit(':').next().and_then(|port| port.parse().ok());
    there(&url, &of, |port| own == Some(port) || app.previews.lock().iter().any(|open| open.port() == port))
        .unwrap_or(url)
}

/// The same for an action that goes to an address, or waits for the tab to show one.
pub fn aim(app: &App, thread: ThreadId, action: &mut Action) {
    if let Action::Open { url, .. } | Action::Navigate { url } | Action::Wait(Wait { url: Some(url), .. }) = action {
        *url = meant(app, thread, std::mem::take(url));
    }
}

/// `None` for an address that stays: `is_ours` says which ports of this machine the core serves itself.
fn there(url: &str, of: &BoiteosThread, is_ours: impl Fn(u16) -> bool) -> Option<String> {
    let port = HERE.captures(url)?.get(1)?;
    let rest = &url[port.end()..];
    let port = port.as_str().parse().ok().filter(|port| *port > 0 && !is_ours(*port))?;
    Some(format!("http://{port}.{}.{}.localhost:{PROXY}{rest}", of.thread, of.project))
}

/// Both names in the small letters the proxy compares, if BoiteOS could have given them. They come from an agent, and
/// choose a server on that proxy and nothing else: a slash, a port or a login in one would choose another host.
fn names(said: &BoiteosThread) -> Option<BoiteosThread> {
    let name = |name: &str, also: &str| {
        let is_letter = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
        let is_one = (1..=64).contains(&name.len())
            && name.starts_with(is_letter)
            && name.chars().all(|letter| is_letter(letter) || also.contains(letter));
        is_one.then(|| name.to_ascii_lowercase())
    };
    Some(BoiteosThread { thread: name(&said.thread, "-")?, project: name(&said.project, "-.")? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(thread: &str, project: &str) -> BoiteosThread {
        BoiteosThread { thread: thread.into(), project: project.into() }
    }

    #[test]
    fn only_a_port_of_this_machine_that_is_not_ours_is_the_agents() {
        let to = |url| there(url, &of("fix_login", "shop"), |port| port == 3773);
        for (url, rest) in [
            ("http://localhost:5173/", "/"),
            ("http://localhost:5173", ""),
            ("http://127.0.0.1:5173/a/b?next=%2Fc&x=1#d", "/a/b?next=%2Fc&x=1#d"),
            ("http://[::1]:5173?q=http://localhost:9/#top", "?q=http://localhost:9/#top"),
            ("HTTP://LocalHost:05173/**", "/**"),
        ] {
            assert_eq!(to(url), Some(format!("http://5173.fix_login.shop.localhost:8070{rest}")), "{url}");
        }
        for url in [
            "https://localhost:5173/",
            "http://localhost:3773/",
            "http://127.0.0.1:3773/x",
            "http://[::1]:3773",
            "http://app.localhost:5173/",
            "http://5173.fix_login.shop.localhost:8070/",
            "http://example.com:5173/",
            "http://192.168.1.20:5173/",
            "http://127.0.0.2:5173/",
            "http://localhost.example.com:5173/",
            "http://localhost/",
            "http://localhost:0/",
            "http://localhost:70000/",
            "http://localhost:5173@example.com/",
            "http://example.com/?u=http://localhost:5173/",
            "**/cart",
        ] {
            assert_eq!(to(url), None, "{url}");
        }
    }

    #[test]
    fn a_name_is_one_that_boiteos_gives() {
        for (said, kept) in [
            (of("Boite_wt_1a2b", "SHOP2"), of("boite_wt_1a2b", "shop2")),
            (of("fix-login", "my.app"), of("fix-login", "my.app")),
            (of(&"a".repeat(64), "b"), of(&"a".repeat(64), "b")),
        ] {
            assert_eq!(names(&said), Some(kept));
        }
        for wrong in
            ["", "a/b", "a:1", "a@b", "a b", "a?b", "a#b", "a\\b", "a%2f", "-a", ".a", "é", "a\n", &"a".repeat(65)]
        {
            assert_eq!(names(&of(wrong, "shop")), None, "{wrong}");
            assert_eq!(names(&of("fix_login", wrong)), None, "{wrong}");
        }
        assert_eq!(names(&of("a.b", "shop")), None);
    }
}
