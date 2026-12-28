//! The paths that a text names, as text: they are written the way of the machine they are on, which may be another than
//! this one. `Path` would read them the way of this computer.

/// `C:\x` or `c:/x`: only a Windows machine can mean it.
fn is_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

/// From the root of the disk of some machine.
pub fn is_absolute(path: &str) -> bool {
    is_drive(path) || path.starts_with('/')
}

/// Whether a machine of this system cannot have it: a network drive of the person's computer, named on a server. One
/// whose system is not known yet is asked.
pub fn is_foreign(path: &str, os: &str) -> bool {
    is_drive(path) && !["", "windows"].contains(&os)
}

/// How much of a path is its root: `//server/share/`, `C:/` or `/`.
fn root(path: &str) -> usize {
    if let Some(share) = path.strip_prefix("//") {
        let mut parts = share.splitn(3, '/');
        if let (Some(server @ [_, ..]), Some(name @ [_, ..])) =
            (parts.next().map(str::as_bytes), parts.next().map(str::as_bytes))
        {
            return 3 + server.len() + name.len() + usize::from(parts.next().is_some());
        }
    }
    if is_drive(path) { 3 } else { usize::from(path.starts_with('/')) }
}

/// A path from the root of its disk, read from this folder, with none of its steps going back. It has the separators of
/// its machine.
pub fn whole(path: &str, folder: Option<&str>) -> String {
    let is_rooted = is_drive(path) || path.starts_with(['/', '\\']);
    let folder = folder.filter(|folder| !is_rooted && !folder.is_empty());
    let text = folder
        .map_or_else(|| path.into(), |folder| format!("{}/{path}", folder.trim_end_matches('/')))
        .replace('\\', "/");
    let (root, rest) = text.split_at(root(&text));
    let mut parts = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => drop(parts.pop()),
            // Nothing is above the root.
            ".." if !root.is_empty() => {}
            part => parts.push(part),
        }
    }
    let between = if root.is_empty() || root.ends_with('/') { "" } else { "/" };
    let end = if !parts.is_empty() && text.ends_with('/') { "/" } else { "" };
    let whole = format!("{root}{between}{}{end}", parts.join("/"));
    // One of Windows by its look, or by the folder it was read from.
    let is_windows = is_drive(&whole) || whole.starts_with("//") || folder.is_some_and(|folder| folder.contains('\\'));
    if is_windows { whole.replace('/', "\\") } else { whole }
}

/// What a whole path is called from this folder, with `/`. Nothing when it is not in there.
pub fn within(folder: &str, path: &str) -> Option<String> {
    let plain = |path: &str| whole(path, None).replace('\\', "/").trim_end_matches('/').to_string();
    let (folder, path) = (plain(folder), plain(path));
    let (start, rest) = path.split_at_checked(folder.len())?;
    // There a name is the same whatever its case. A disk alone has lost what ends it.
    let is_windows = is_drive(&format!("{folder}/")) || folder.starts_with("//");
    let is_same = if is_windows { start.to_lowercase() == folder.to_lowercase() } else { start == folder };
    (is_same && (rest.is_empty() || rest.starts_with('/'))).then(|| rest.trim_start_matches('/').into())
}

/// The last name of a path, whichever way it is written.
pub fn name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_written_the_way_of_its_machine() {
        for (path, folder, expected) in [
            ("./c.rs", "/a/b", "/a/b/c.rs"),
            ("../c/d.rs", "/a/b", "/a/c/d.rs"),
            ("/etc/hosts", "/a/b", "/etc/hosts"),
            ("/home/one/x", r"C:\site", "/home/one/x"),
            ("src/a.rs", r"C:\site", r"C:\site\src\a.rs"),
            ("N:/dev/pulls/", "/a/b", r"N:\dev\pulls\"),
            ("N:/", "/a/b", r"N:\"),
            ("C:/../../a", "/a/b", r"C:\a"),
            ("//nas/dev/../a", "/a/b", r"\\nas\dev\a"),
            ("/../a", "/a/b", "/a"),
            ("src/a.rs", "/", "/src/a.rs"),
            ("src/a.rs", "C:/", r"C:\src\a.rs"),
        ] {
            assert_eq!(whole(path, Some(folder)), expected, "{path} from {folder}");
        }
    }

    #[test]
    fn a_path_is_in_a_folder_by_whole_names() {
        for (folder, path, expected) in [
            ("/a/b", "/a/b/c/d.rs", Some("c/d.rs")),
            ("/a/b/", "/a/b/c/", Some("c")),
            ("/a/b", "/a/b", Some("")),
            ("/a/b", "/a/bc/d.rs", None),
            ("/a/b", "/A/b/c", None),
            (r"C:\Site", "c:/site/src/a.rs", Some("src/a.rs")),
            (r"C:\", "c:/a/b", Some("a/b")),
            (r"\\NAS\dev", "//nas/dev/a", Some("a")),
            ("/", "/a/b", Some("a/b")),
            ("/a/b", r"N:\dev", None),
            ("/a/é", "/a/èb", None),
        ] {
            assert_eq!(within(folder, path).as_deref(), expected, "{path} in {folder}");
        }
    }

    #[test]
    fn a_drive_is_never_on_a_server() {
        assert!(is_foreign("N:/dev", "linux") && is_foreign(r"n:\dev", "macos"));
        assert!(!is_foreign("N:/dev", "windows") && !is_foreign("N:/dev", "") && !is_foreign("/dev", "linux"));
        assert!(is_absolute("N:/dev") && is_absolute("/dev") && !is_absolute("dev/a") && !is_absolute("N:a"));
        assert_eq!([name(r"N:\dev\pulls\"), name("/a/b.rs"), name("/")], ["pulls", "b.rs", "/"]);
    }
}
