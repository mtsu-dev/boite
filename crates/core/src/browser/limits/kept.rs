//! What an action may ask of what outlives its page: downloads, recordings, recipes, passkeys and cookies.

use super::{WAITS, has, length, within};
use crate::{
    browser::downloads,
    error::{Result, refuse},
};
use api::browser::{Action, Cookie, Passkey, PasskeyDecision, RECORDING_CHUNK, RECORDING_MAX};

pub fn check(action: &Action) -> Result<()> {
    match action {
        Action::DownloadWait { download_id, timeout_ms } => {
            need!(is_download(download_id), "downloadId must come from browser downloads");
            need!(within(*timeout_ms, WAITS), "download wait timeout must be an integer from 100 to 15000 ms");
        }
        Action::DownloadRead { download_id, offset, max_bytes } => {
            need!(is_download(download_id), "downloadId must come from browser downloads");
            need!(*offset <= downloads::LARGEST, "download offset must be an integer within the download");
            let most = downloads::CHUNK;
            need!(within(*max_bytes, 1..=most), "download maxBytes must be an integer from 1 to {most}");
        }
        Action::DownloadDiscard { download_id } => {
            need!(is_download(download_id), "downloadId must come from browser downloads");
        }
        Action::RecordingStart { frame_rate, .. } => {
            need!(matches!(frame_rate, None | Some(30 | 60)), "recording frameRate must be 30 or 60");
        }
        Action::RecordingDiscard { recording_id } => {
            need!(is_recording(recording_id), "recordingId must come from recording-stop");
        }
        Action::RecordingRead { recording_id, offset, max_bytes } => {
            need!(is_recording(recording_id), "recordingId must come from recording-stop");
            need!(*offset <= RECORDING_MAX, "recording offset must be an integer within {} MB", RECORDING_MAX >> 20);
            let most = RECORDING_CHUNK;
            need!(within(*max_bytes, 1..=most), "recording maxBytes must be an integer from 1 to {most}");
        }
        Action::RecipeGet { name } | Action::RecipeDelete { name } => recipe(name)?,
        Action::RecipeResult { name, error, .. } => {
            recipe(name)?;
            need!(
                error.as_ref().is_none_or(|error| length(error) <= 2000),
                "a recipe result is ok true or false, with an error of at most 2000 characters"
            );
        }
        Action::RecipeSave { name, about, usage, source, sites } => {
            recipe(name)?;
            let is_line = |line: &str| !line.contains(|letter| letter < ' ');
            need!(
                has(about, 300) && !about.trim().is_empty() && is_line(about),
                "a recipe needs --about, one line of 1 to 300 characters saying what it does"
            );
            need!(
                usage.as_ref().is_none_or(|usage| length(usage) <= 200 && is_line(usage)),
                "recipe --usage is one line of at most 200 characters"
            );
            need!(has(source, 65_536), "a recipe script holds 1 to 65536 characters");
            need!(
                sites.len() <= 20 && sites.iter().all(|site| is_host(site)),
                "recipe sites must be at most 20 host names"
            );
        }
        Action::Passkey { decision, request_id, passkeys } => {
            check_passkey(*decision, request_id.as_deref(), passkeys.as_deref())?;
        }
        _ => {}
    }
    Ok(())
}

fn check_passkey(decision: PasskeyDecision, request: Option<&str>, passkeys: Option<&[Passkey]>) -> Result<()> {
    if decision == PasskeyDecision::Status {
        need!(request.is_none() && passkeys.is_none(), "browser passkey status takes no request");
        return Ok(());
    }
    need!(request.is_some_and(is_request), "requestId must come from browser passkey status");
    if decision != PasskeyDecision::Use {
        need!(passkeys.is_none(), "passkeys go with browser passkey use");
        return Ok(());
    }
    let passkeys = passkeys.unwrap_or_default();
    need!((1..=20).contains(&passkeys.len()), "browser passkey use needs 1 to 20 passkeys");
    let binary = |text: &str, most| {
        has(text, most) && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    };
    for passkey in passkeys {
        let id = binary(&passkey.credential_id, 1366);
        need!(id, "a passkey credentialId must be base64url of at most 1024 bytes");
        need!(has(&passkey.rp_id, 253), "a passkey needs the rpId of its site");
        need!(binary(&passkey.private_key, 8192), "a passkey privateKey must be its PKCS #8 key in base64url");
        let user = passkey.user_handle.as_ref().is_none_or(|user| binary(user, 86));
        need!(user, "a passkey userHandle must be base64url of at most 64 bytes");
    }
    Ok(())
}

/// As the cookies of another browser come.
pub fn check_cookies(cookies: &[Cookie]) -> Result<()> {
    need!((1..=5000).contains(&cookies.len()), "cookies must list 1 to 5000 cookies");
    for Cookie { name, value, domain, path, expires, .. } in cookies {
        need!(
            length(name) <= 1024 && length(name) + length(value) <= 4096,
            "a cookie's name and value must be strings of at most 4096 characters together"
        );
        let is_host = has(domain, 255) && !domain.contains(|letter: char| letter == '/' || letter.is_whitespace());
        need!(is_host, "a cookie needs the domain it belongs to");
        need!(has(path, 2048) && path.starts_with('/'), "a cookie path must start with /");
        let ends = expires.is_none_or(|at| at.is_finite() && at > 0.0);
        need!(ends, "cookie expires must be a time in seconds");
    }
    Ok(())
}

fn is_download(id: &str) -> bool {
    id.strip_prefix("dl-").is_some_and(|rest| {
        (1..=36).contains(&rest.len()) && rest.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    })
}

fn is_recording(id: &str) -> bool {
    has(id, 80) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub fn is_request(id: &str) -> bool {
    let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    id.strip_prefix("pk-").is_some_and(|rest| rest.len() == 12 && rest.bytes().all(is_hex))
}

fn is_host(site: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte);
    let six = site.strip_prefix('[').and_then(|site| site.strip_suffix(']'));
    let is_six =
        |inner: &str| !inner.is_empty() && inner.bytes().all(|byte| byte.is_ascii_hexdigit() || b":.".contains(&byte));
    has(site, 253) && (six.is_some_and(is_six) || site.bytes().all(plain))
}

/// What a recipe is called: its file is too.
fn recipe(name: &str) -> Result<()> {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    need!(
        has(name, 48) && name.bytes().all(plain) && !name.starts_with('-'),
        "a recipe name is 1 to 48 lowercase letters, digits and `-`, starting with a letter or digit"
    );
    Ok(())
}

/// The id of a profile that a person names: a folder is called so.
pub fn check_profile(id: &str) -> Result<()> {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    need!(
        has(id, 40) && id.bytes().all(plain) && !id.starts_with('-'),
        "a browser profile id is 1 to 40 lowercase letters, digits and `-`, starting with a letter or digit"
    );
    need!(!["default", "private"].contains(&id), "{id} is a built-in browser profile");
    Ok(())
}
