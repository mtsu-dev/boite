//! What a file says of one operating system: where the program is, how it starts, and what installs and updates it.

use super::{
    field::{Checked, Field, climbs, is_rooted},
    install::{is_digest, is_plain},
    pi,
};
use serde_json::json;

pub fn check(profile: &Field, protocol: &str) -> Checked {
    profile.holds(&[
        "detect",
        "executable",
        "launch",
        "install",
        "update",
        "isolation",
        "env",
        "unsetEnv",
        "session",
        "close",
    ])?;
    let empty = json!(null);
    let given = |name: &str| profile.given(name).filter(|field| !field.is(&empty));
    if let Some(detect) = given("detect") {
        detect.holds(&["command", "file"])?;
        for name in ["command", "file"] {
            detect.given(name).map_or(Ok(""), |field| field.text())?;
        }
    }
    for place in given("executable").map_or(Ok(vec![]), |field| field.list())? {
        check_place(&place, protocol)?;
    }
    if let Some(isolation) = given("isolation") {
        isolation.is_map_of_texts()?;
    }
    for (field, inside) in [("launch", "args"), ("close", "processes")] {
        let Some(field) = profile.given(field) else { continue };
        field.holds(&[inside])?;
        field.given(inside).map_or(Ok(vec![]), |list| list.texts())?;
    }
    if let Some(args) = profile.at("launch").given("args").filter(|_| protocol == "pi") {
        pi::check(&args)?;
    }
    profile.given("env").map_or(Ok(()), |field| field.is_map_of_texts())?;
    for list in ["unsetEnv", "session"] {
        profile.given(list).map_or(Ok(vec![]), |field| field.texts())?;
    }
    if let Some(install) = profile.given("install") {
        match install.list() {
            Ok(each) if each.is_empty() => return install.must_be("a release, or one for each processor"),
            Ok(each) => each.iter().try_for_each(check_install)?,
            Err(_) => check_install(&install)?,
        }
    }
    profile.given("update").map_or(Ok(()), |field| check_update(&field))
}

/// A name of npm: `name` or `@scope/name`.
fn is_package(name: &str) -> bool {
    let is_name = |name: &str| {
        name.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
            && name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'~' | b'-'))
    };
    match name.strip_prefix('@') {
        Some(scoped) => scoped.split_once('/').is_some_and(|(scope, name)| is_name(scope) && is_name(name)),
        None => is_name(name),
    }
}

fn check_place(place: &Field, protocol: &str) -> Checked {
    place.holds(&["kind", "value", "updateEnv", "major"])?;
    let (kind, value) = (place.at("kind"), place.at("value"));
    let (is, text) = (kind.word("candidate kind", &["path", "file", "npm"])?, value.text()?);
    let (package, program) = text.split_once('#').unwrap_or((text, "any"));
    let is_program = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
    if is == "npm" && !(is_package(package) && !program.is_empty() && program.bytes().all(is_program)) {
        return value.wrong(
            "an npm package name, @scope/name, with an optional #bin",
            format!("{text} is not an npm package name"),
        );
    }
    if text.contains("{npmRoot}") && (is != "file" || !text.starts_with("{npmRoot}/")) {
        return value.wrong(
            "{npmRoot} only at the start of a file candidate, followed by a separator",
            format!("{text} places {{npmRoot}} where it cannot expand"),
        );
    }
    place.given("updateEnv").map_or(Ok(()), |field| field.is_map_of_texts())?;
    if let Some(major) = place.given("major") {
        if is == "npm" {
            return major.wrong("a path or file candidate", "an npm candidate names its package and takes no major");
        }
        major.number()?;
    }
    // Only these start a program with a script in front of what the file says.
    if is == "npm" && !["pi", "dsh", "acp"].contains(&protocol) {
        return kind.wrong(
            "path or file for this protocol",
            format!("an npm candidate needs the pi, dsh or acp protocol, not {protocol}"),
        );
    }
    Ok(())
}

/// A release that Boite downloads: what it hashes to, and every file that has to come out of it.
fn check_install(install: &Field) -> Checked {
    install.holds(&["version", "url", "sha256", "archiveBytes", "files", "arch", "format", "latest"])?;
    for (name, known, expected) in [
        ("arch", ["x64", "arm64"].as_slice(), "x64 or arm64"),
        ("format", &["zip", "binary", "tgz"], "zip, binary or tgz"),
    ] {
        if let Some(field) = install.given(name)
            && !known.iter().any(|known| field.is(&json!(known)))
        {
            return field.must_be(expected);
        }
    }
    let (url, sha256, files) = (install.at("url"), install.at("sha256"), install.at("files"));
    if !["http://", "https://"].iter().any(|scheme| url.text().is_ok_and(|url| url.starts_with(scheme))) {
        url.text()?;
        return url.must_be("an http or https url");
    }
    if !is_digest(sha256.text()?) {
        return sha256.wrong("64 hexadecimal characters", format!("{} is not a sha256 digest", sha256.name));
    }
    let whole = install.at("archiveBytes").number()?;
    let listed = files.list()?;
    if listed.is_empty() {
        return files.wrong("at least one file", format!("{} must name the executable at least", files.name));
    }
    let sizes: Vec<u64> = listed.iter().map(check_file).collect::<Checked<_>>()?;
    let is_binary = install.at("format").is(&json!("binary"));
    if is_binary && sizes != [whole] {
        return files.wrong(
            "one file whose bytes equal archiveBytes",
            format!("{} must describe the downloaded binary", files.name),
        );
    }
    let version = install.at("version");
    if !is_plain(version.text()?) {
        return version.wrong(
            "letters, digits and . _ + -, starting with a letter or digit",
            format!("{} is not a plain version: {}", version.name, version.text()?),
        );
    }
    let Some(latest) = install.given("latest") else { return Ok(()) };
    if !is_binary {
        // What a publisher says of a release is one file and its size.
        return latest.wrong(
            "format \"binary\"",
            format!("{} needs format \"binary\": a manifest describes one binary", latest.name),
        );
    }
    check_latest(&latest)
}

/// How large it is.
fn check_file(file: &Field) -> Checked<u64> {
    file.holds(&["path", "bytes", "executable"])?;
    let field = file.at("path");
    let path = field.text()?;
    if climbs(path) {
        return field.wrong("a path with no \"..\" segment", format!("{} escapes the release: {path}", field.name));
    }
    if is_rooted(path) {
        return field.wrong("a relative path inside the archive", format!("{} must be relative: {path}", field.name));
    }
    file.given("executable").map_or(Ok(false), |field| field.flag())?;
    file.at("bytes").number()
}

fn check_latest(latest: &Field) -> Checked {
    latest.holds(&["versionUrl", "manifest", "platform", "url"])?;
    let platform = latest.at("platform");
    let named = platform.text()?;
    if !named.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)) {
        return platform.wrong(
            "a manifest platform key such as win32-x64",
            format!("{} is not a platform key: {named}", platform.name),
        );
    }
    // The first is read before any version is known.
    for (name, names_version) in [("versionUrl", false), ("manifest", true), ("url", true)] {
        let field = latest.at(name);
        let url = field.text()?;
        if !url.starts_with("https://") {
            return field.must_be("an https url");
        }
        if url.contains("{version}") != names_version {
            return field.must_be(if names_version { "a url containing {version}" } else { "a url without {version}" });
        }
    }
    Ok(())
}

fn check_update(update: &Field) -> Checked {
    update.holds(&["versionArgs", "latestNpm", "latestArgs", "args", "standalone"])?;
    let args = update.at("args");
    if args.texts()?.is_empty() {
        return args.wrong(
            "the updater's arguments, such as [\"update\"]",
            format!("{} must name at least one argument", args.name),
        );
    }
    for list in ["versionArgs", "latestArgs"] {
        update.given(list).map_or(Ok(vec![]), |field| field.texts())?;
    }
    let npm = update.given("latestNpm");
    if let Some(npm) = &npm {
        let name = npm.text()?;
        if !is_package(name) {
            return npm.wrong("an npm package name, such as @scope/name", format!("{name} is not an npm package name"));
        }
        if update.given("latestArgs").is_some() {
            return update.wrong(
                "latestNpm or latestArgs, not both",
                format!("{} names two sources for the newest version", update.name),
            );
        }
    }
    let Some(alone) = update.given("standalone") else { return Ok(()) };
    alone.holds(&["npm", "path"])?;
    if npm.is_none() {
        return alone.wrong(
            "latestNpm beside it",
            format!("{} needs latestNpm, which names the release it installs", alone.name),
        );
    }
    let (package, path) = (alone.at("npm"), alone.at("path"));
    let (name, member) = (package.text()?, path.text()?);
    if !is_package(&name.replace("{arch}", "x64")) {
        return package
            .wrong("an npm package name, such as @scope/name-{arch}", format!("{name} is not an npm package name"));
    }
    if climbs(member) || is_rooted(member) || member.contains('\\') || member.ends_with('/') {
        return path.wrong(
            "a relative member path inside the tarball, such as package/bin/agent",
            format!("{} is not a plain member path: {member}", path.name),
        );
    }
    Ok(())
}
