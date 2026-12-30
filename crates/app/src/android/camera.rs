//! How a phone is given the link of a machine. It has no reader of codes of its own yet: the link is pasted.

use super::{ORIGIN, keep, page};
use percent_encoding::percent_decode_str;

/// Whether the camera reads the code of a machine here.
pub const SEES: bool = false;

pub fn scan(_: &str, _: impl FnOnce(Option<String>) + 'static) {}

/// Gives what was copied.
pub fn copied(then: impl FnOnce(String) + 'static) {
    then(super::copied());
}

/// Goes to the machine of a link, or says that it is none.
pub fn pairs(link: &str) -> bool {
    let Some((origin, grant)) = read(link) else { return false };
    if origin != super::origin() {
        page::lets_go();
        keep(ORIGIN, Some(&origin));
    }
    page::grants(&grant);
    page::looks();
    true
}

/// Which machine a link is of, and what it lets in with. `packages/ui` gives the machine apart when another page is to
/// open it.
fn read(link: &str) -> Option<(String, String)> {
    let (own, rest) = origin(link)?;
    let query = rest.split_once('?')?.1.split('#').next()?;
    let said = |name: &str| {
        let parts = query.split('&').filter_map(|part| part.split_once('='));
        let of = parts.filter(|(of, _)| *of == name).map(|(_, said)| said.replace('+', " ")).next()?;
        Some(percent_decode_str(&of).decode_utf8_lossy().into_owned()).filter(|said| !said.is_empty())
    };
    let core = match said("core") {
        Some(core) => origin(&core)?.0,
        None => own,
    };
    Some((core, said("grant")?))
}

/// The beginning of an address, and what follows it.
fn origin(address: &str) -> Option<(String, &str)> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, rest) = rest.split_at(end);
    let is_one = matches!(&*scheme, "http" | "https") && !host.is_empty() && !host.contains(['@', ' ']);
    is_one.then(|| (format!("{scheme}://{}", host.to_ascii_lowercase()), rest))
}
