//! `boite browser passkey`: how an agent answers a page that asks for a passkey. They come and go in the shape that
//! Bitwarden keeps them in (`login.fido2Credentials`). The key of one is written to a file, never printed: what is
//! printed stays in the conversation.

use super::{Boite, Said, files, told::iso, words::Words};
use anyhow::{Context, Result, anyhow, bail, ensure};
use api::{
    Time,
    browser::{Action, MadePasskey, Passkey, PasskeyDecision, PasskeyKind, PasskeyRequest},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
};

/// An export of a few thousand items.
const LARGEST: u64 = 16 << 20;
/// The most that a request takes.
const OFFERED: usize = 20;
const USAGE: &str = "browser passkey takes status, use <id> <file|->, create <id> <file> or cancel <id>";
/// A vault that holds a passkey inside one of these.
const HOLDERS: [&str; 5] = ["items", "login", "fido2Credentials", "passkey", "passkeys"];

/// The id of a passkey is a GUID in a vault, or `b64.` and its bytes. Here it is its bytes in base64url.
fn id_of(kept: &str) -> String {
    let digits: Vec<u8> = kept.bytes().filter(|byte| *byte != b'-').collect();
    let is_guid = kept.len() == 36 && digits.len() == 32 && digits.iter().all(u8::is_ascii_hexdigit);
    if is_guid {
        let byte = |two: &[u8]| u8::from_str_radix(&String::from_utf8_lossy(two), 16).unwrap_or_default();
        return URL_SAFE_NO_PAD.encode(digits.chunks(2).map(byte).collect::<Vec<_>>());
    }
    url_safe(kept.strip_prefix("b64.").unwrap_or(kept))
}

fn vault_id(id: &str) -> String {
    let bytes = URL_SAFE_NO_PAD.decode(id).unwrap_or_default();
    if bytes.len() != 16 {
        return format!("b64.{id}");
    }
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    [0..8, 8..12, 12..16, 16..20, 20..32].map(|part| &digits[part]).join("-")
}

/// Base64 of either alphabet.
fn url_safe(text: &str) -> String {
    text.trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// Every passkey of a JSON document: an item of a vault, a list of them, an export, or what `create` wrote.
fn passkeys_in(document: &Value, depth: usize) -> Vec<Passkey> {
    match document {
        Value::Array(list) if depth > 0 => list.iter().flat_map(|one| passkeys_in(one, depth - 1)).collect(),
        Value::Object(fields) => match passkey_of(document) {
            Some(passkey) => vec![passkey],
            None if depth == 0 => vec![],
            None => HOLDERS
                .iter()
                .filter_map(|name| fields.get(*name))
                .flat_map(|held| passkeys_in(held, depth - 1))
                .collect(),
        },
        _ => vec![],
    }
}

fn passkey_of(record: &Value) -> Option<Passkey> {
    let text = |name: &str| record[name].as_str().filter(|text| !text.is_empty());
    let count = record.get("counter").or(record.get("signCount"));
    let count = count.and_then(|count| count.as_str().map_or_else(|| count.as_u64(), |count| count.parse().ok()));
    Some(Passkey {
        credential_id: id_of(text("credentialId")?),
        rp_id: text("rpId")?.into(),
        private_key: url_safe(text("keyValue").or(text("privateKey"))?),
        user_handle: text("userHandle").map(url_safe),
        sign_count: count.and_then(|count| u32::try_from(count).ok()).filter(|count| *count > 0),
    })
}

/// The kind of a key, from the name it has in its own bytes. One that is not known is kept all the same: its site has
/// the other half already.
fn kind_of(key: &str) -> (&'static str, &'static str) {
    let key = URL_SAFE_NO_PAD.decode(key).unwrap_or_default();
    let has = |name: &[u8]| key.windows(name.len()).take(48).any(|part| part == name);
    if has(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]) {
        ("ECDSA", "P-256")
    } else if has(&[0x2b, 0x65, 0x70]) {
        ("EdDSA", "")
    } else if has(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]) {
        ("RSA", "")
    } else {
        ("", "")
    }
}

fn for_a_vault(made: &MadePasskey, at: Time) -> Value {
    let MadePasskey { passkey, discoverable, rp_name, user_name, user_display_name } = made;
    let (algorithm, curve) = kind_of(&passkey.private_key);
    let mut kept = json!({
        "credentialId": vault_id(&passkey.credential_id),
        "keyType": "public-key",
        "keyAlgorithm": algorithm,
        "keyCurve": curve,
        "keyValue": passkey.private_key,
        "rpId": passkey.rp_id,
        "counter": passkey.sign_count.unwrap_or(0).to_string(),
        "discoverable": discoverable.to_string(),
        "creationDate": iso(at),
    });
    let told = [
        ("rpName", rp_name),
        ("userHandle", &passkey.user_handle),
        ("userName", user_name),
        ("userDisplayName", user_display_name),
    ];
    for (name, value) in told {
        if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
            kept[name] = json!(value);
        }
    }
    kept
}

/// One that waits, and the commands that answer it.
fn told(request: &PasskeyRequest, now: Time) -> Vec<String> {
    let PasskeyRequest { id, rp_id, .. } = request;
    let (what, answer) = match request.kind {
        PasskeyKind::Get => {
            let allowed = request.allowed.as_deref().unwrap_or_default();
            let first = allowed.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ");
            let which = match allowed.len() {
                0 => "with any of its passkeys".into(),
                1 => format!("naming 1 passkey: {first}"),
                count => format!("naming {count} passkeys: {first}{}", if count > 3 { ", ..." } else { "" }),
            };
            (format!("sign-in to {rp_id} {which}"), format!("use {id} <vault item json|->"))
        }
        PasskeyKind::Create => {
            let name = request.user.as_ref().map(|user| user.name.as_str()).filter(|name| !name.is_empty());
            let site = request.rp_name.as_deref().filter(|name| !name.is_empty()).unwrap_or(rp_id);
            let what = format!("new passkey for {} at {site} ({rp_id})", name.unwrap_or("an account"));
            (what, format!("create {id} <new file>"))
        }
    };
    let left = ((request.until - now.0).max(0) + 500) / 1000;
    vec![
        format!("{id}  {what}"),
        format!("  from {} in {}; refused in {left} s without an answer", request.origin, request.tab_id),
        format!("  boite browser passkey {answer}, or boite browser passkey cancel {id}"),
    ]
}

pub async fn passkey(boite: &Boite, typed: &[String]) -> Result<Said> {
    let mut words = Words::new("passkey", typed);
    let command = words.next().unwrap_or_else(|| "status".into());
    let (id, file) = (words.next(), words.next());
    ensure!(words.rest.is_empty(), USAGE);
    if command == "status" {
        ensure!(id.is_none(), USAGE);
        let requests = boite.requests().await?;
        let mut lines: Vec<_> = requests.iter().flat_map(|request| told(request, Time::now())).collect();
        if lines.is_empty() {
            lines.push("no passkey request waits in this conversation".into());
        }
        return Said::new(lines, &json!({ "requests": requests }));
    }
    ensure!(["use", "create", "cancel"].contains(&command.as_str()), USAGE);
    let id =
        id.with_context(|| format!("browser passkey {command} needs the request id browser passkey status shows"))?;
    match (command.as_str(), file) {
        ("cancel", None) => {
            boite.answer(PasskeyDecision::Cancel, &id, None).await?;
            let line = format!(
                "✓ Refused {id}; the page heard what closing its dialog would say, and may offer another way in"
            );
            Said::new([line], &json!({ "ok": true, "cancelled": true }))
        }
        ("cancel", Some(_)) => bail!(USAGE),
        ("use", Some(file)) => sign_in(boite, &id, &file).await,
        ("use", None) => bail!("browser passkey use needs a vault item file, or - for stdin"),
        (_, Some(file)) if file != "-" => create(boite, &id, &file).await,
        _ => bail!("browser passkey create needs a new file to write the passkey and its private key to"),
    }
}

async fn sign_in(boite: &Boite, id: &str, file: &str) -> Result<Said> {
    let request = boite.requests().await?.into_iter().find(|request| request.id == id);
    let request = request.with_context(|| {
        format!("no passkey request {id} waits in this conversation; boite browser passkey status lists those that do")
    })?;
    let name = if file == "-" { "stdin" } else { file };
    let mut text = String::new();
    let from: Box<dyn Read> = match file {
        "-" => Box::new(io::stdin()),
        file => Box::new(File::open(file).with_context(|| format!("could not read {file}"))?),
    };
    from.take(LARGEST + 1).read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= LARGEST, "{name} holds more than {} MB; give the vault item alone", LARGEST >> 20);
    // Never with what is wrong in it: that can be a key.
    let document = serde_json::from_str(&text).map_err(|_| {
        anyhow!(
            "{name} is not JSON: give a vault item (bw get item), an export, or a file browser passkey create wrote"
        )
    })?;
    let all = passkeys_in(&document, 6);
    let site = &request.rp_id;
    let of_site: Vec<_> =
        all.iter().filter(|one| one.rp_id.eq_ignore_ascii_case(site)).take(OFFERED).cloned().collect();
    if of_site.is_empty() {
        ensure!(!all.is_empty(), "{name} holds no passkey: a vault item keeps them in login.fido2Credentials");
        let others: BTreeSet<_> = all.iter().map(|one| one.rp_id.as_str()).collect();
        let others = others.into_iter().take(5).collect::<Vec<_>>().join(", ");
        bail!("none of the {} passkeys in {name} is for {site} (they are for {others})", all.len());
    }
    let value = boite.answer(PasskeyDecision::Use, id, Some(of_site)).await?;
    let used = value["credentialId"].as_str().unwrap_or_default();
    Said::new([format!("✓ Signed in to {site} with passkey {used}")], &value)
}

async fn create(boite: &Boite, id: &str, file: &str) -> Result<Said> {
    let path = std::path::absolute(file)?;
    // Before the site makes one: the key of a passkey whose file cannot be written would be lost.
    let opened = File::create_new(&path).and_then(|_| host::private_file(&path));
    let mut opened = opened.map_err(|error| {
        let why = match error.kind() {
            ErrorKind::AlreadyExists => "EEXIST".into(),
            ErrorKind::NotFound => "ENOENT".into(),
            ErrorKind::PermissionDenied => "EACCES".into(),
            _ => error.to_string(),
        };
        anyhow!("cannot write a new file at {} ({why}); passkey request {id} still waits", path.display())
    })?;
    let made = async {
        let value = boite.answer(PasskeyDecision::Create, id, None).await?;
        anyhow::Ok(for_a_vault(&serde_json::from_value(value["passkey"].clone())?, Time::now()))
    };
    let mut made = match made.await {
        Ok(made) => made,
        Err(error) => {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
    };
    opened.write_all(format!("{made:#}\n").as_bytes())?;
    let path = files::shown(&path)?;
    let who = made["userName"].as_str().unwrap_or("its account");
    let [passkey, site] = ["credentialId", "rpId"].map(|name| made[name].as_str().unwrap_or_default());
    let lines = [
        format!("✓ The site registered passkey {passkey} for {who} at {site}"),
        format!(
            "  saved with its private key to {path}: add it to the vault item's login.fido2Credentials, then delete the file"
        ),
    ];
    let value = json!({ "ok": true, "path": path });
    made.as_object_mut().map(|made| made.remove("keyValue"));
    let mut value = value;
    value["passkey"] = made;
    Said::new(lines, &value)
}

impl Boite {
    async fn requests(&self) -> Result<Vec<PasskeyRequest>> {
        let status = Action::Passkey { decision: PasskeyDecision::Status, request_id: None, passkeys: None };
        let listed = self.act(None, status).await?.value.unwrap_or_default();
        Ok(serde_json::from_value(listed["requests"].clone())?)
    }

    async fn answer(&self, decision: PasskeyDecision, id: &str, passkeys: Option<Vec<Passkey>>) -> Result<Value> {
        let answer = Action::Passkey { decision, request_id: Some(id.into()), passkeys };
        Ok(self.act(None, answer).await?.value.unwrap_or_default())
    }

    /// What an action led the page to ask, which an agent may not expect.
    pub(super) async fn passkeys_wait(&self) -> Vec<String> {
        let told = |request: &PasskeyRequest| {
            let first = "  the page asks for a passkey; nobody sees a dialog, so it waits for you:".to_string();
            let lines = told(request, Time::now()).into_iter().map(|line| format!("    {line}"));
            [first].into_iter().chain(lines).collect::<Vec<_>>()
        };
        self.requests().await.unwrap_or_default().iter().flat_map(told).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passkey_goes_to_a_vault_and_comes_back() {
        const GUID: &str = "6f2b1a3c-0d4e-4f5a-8b6c-7d8e9fa0b1c2";
        let item = json!({ "name": "Shop", "login": { "username": "ada", "fido2Credentials": [
            { "credentialId": GUID, "keyValue": "MI+/AA==", "rpId": "shop.example", "userHandle": "dXNl", "counter": "4" },
            { "credentialId": "b64.AAECAw", "keyValue": "MIGH", "rpId": "other.example", "counter": "0" },
        ] } });
        for document in [json!({ "items": [item] }), json!([item]), item["login"]["fido2Credentials"].clone(), item] {
            let [first, second] = &passkeys_in(&document, 6)[..] else { panic!("{document}") };
            assert_eq!((vault_id(&first.credential_id), first.private_key.as_str()), (GUID.into(), "MI-_AA"));
            assert_eq!((first.sign_count, second.sign_count), (Some(4), None));
            assert_eq!((second.credential_id.as_str(), second.user_handle.as_ref()), ("AAECAw", None));
        }
        assert!(passkeys_in(&json!({ "login": { "username": "ada" } }), 6).is_empty());
        let passkey = Passkey {
            credential_id: URL_SAFE_NO_PAD.encode([1; 32]),
            rp_id: "shop.example".into(),
            private_key: URL_SAFE_NO_PAD
                .encode([&[0x30, 0x81][..], &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]].concat()),
            user_handle: None,
            sign_count: Some(1),
        };
        let made = MadePasskey {
            passkey,
            discoverable: true,
            rp_name: None,
            user_name: Some("ada".into()),
            user_display_name: None,
        };
        let kept = for_a_vault(&made, Time(1_797_588_000_000));
        assert_eq!(kept["credentialId"], format!("b64.{}", made.passkey.credential_id));
        assert_eq!([&kept["keyCurve"], &kept["counter"], &kept["discoverable"]], ["P-256", "1", "true"]);
        assert_eq!(kept["creationDate"], "2026-12-18T10:00:00.000Z");
        assert!(passkeys_in(&kept, 6)[0] == made.passkey);
    }
}
