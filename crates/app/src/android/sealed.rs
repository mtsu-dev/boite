//! What a push service brings to a phone: the core sealed it for that one alone (RFC 8291), as `push/seal.rs` of the
//! core has it. A browser opens it before its page hears of it, and here it is done by the application.

use crate::{
    notices::{FIVE_HOUR, NEEDS_ANSWER, WEEKLY},
    texts::{DONE, FAILED, Text},
    words::Words,
};
use api::push::{Keys, Label};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use p256::{PublicKey, SecretKey, elliptic_curve::sec1::ToSec1Point};
use ring::{
    aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    error::Unspecified,
    hkdf::{HKDF_SHA256, KeyType, Salt},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CONNECTED: Text = Text("Notifications are connected", "Les notifications sont connectées");

/// What a phone has for the notifications of one core, and gives the public half of.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Own {
    /// What the push service calls this one. It says so of each that it brings.
    pub name: String,
    /// The key of the core that sends.
    pub sender: String,
    secret: String,
    auth: String,
}

/// The number as a UUID (RFC 9562, version 4). Google gives an address for a name of any other shape too, and then
/// refuses every push that is sent there as one to a phone that is gone (410).
fn uuid(number: [u8; 16]) -> String {
    let number = u128::from_be_bytes(number) & !(0xf << 76) & !(0x3 << 62) | 0x4 << 76 | 0x2 << 62;
    let part = |from: u32, bits: u32| number >> from & ((1 << bits) - 1);
    let (a, b, c, d, e) = (part(96, 32), part(80, 16), part(64, 16), part(48, 16), part(0, 48));
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

impl Own {
    pub fn new(sender: &str) -> Option<Self> {
        let random = SystemRandom::new();
        let (mut secret, mut auth, mut name) = ([0; 32], [0; 16], [0; 16]);
        random.fill(&mut auth).ok()?;
        random.fill(&mut name).ok()?;
        // Nearly every number of that size is a key.
        let secret = (0..8).find_map(|_| {
            random.fill(&mut secret).ok()?;
            SecretKey::from_slice(&secret).ok()
        })?;
        Some(Self {
            name: uuid(name),
            sender: sender.into(),
            secret: BASE64.encode(secret.to_bytes()),
            auth: BASE64.encode(auth),
        })
    }

    fn secret(&self) -> Option<SecretKey> {
        SecretKey::from_slice(&BASE64.decode(&self.secret).ok()?).ok()
    }

    pub fn keys(&self) -> Option<Keys> {
        let p256dh = BASE64.encode(self.secret()?.public_key().to_sec1_point(false));
        Some(Keys { p256dh, auth: self.auth.clone() })
    }

    /// What was sealed for this one, or nothing when it was not.
    pub fn opens(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        // The core writes one record alone, so how long one is says nothing.
        let (salt, rest) = sealed.split_at_checked(16)?;
        let (long, rest) = rest.split_at_checked(5)?;
        let (theirs, text) = rest.split_at_checked(long[4].into())?;
        let secret = self.secret()?;
        let shared = secret.diffie_hellman(&PublicKey::from_sec1_bytes(theirs).ok()?);
        let own = secret.public_key().to_sec1_point(false);
        let auth = BASE64.decode(&self.auth).ok()?;
        let mut open = unseal(shared.raw_secret_bytes(), (own.as_bytes(), theirs), &auth, salt, text).ok()?;
        // 2 ends the last record, with nothing but zeros after it.
        let end = open.iter().rposition(|byte| *byte != 0).filter(|end| open[*end] == 2)?;
        open.truncate(end);
        Some(open)
    }
}

/// The number of bytes to derive.
struct Bytes(usize);

impl KeyType for Bytes {
    fn len(&self) -> usize {
        self.0
    }
}

fn unseal(
    shared: &[u8],
    (own, theirs): (&[u8], &[u8]),
    auth: &[u8],
    salt: &[u8],
    text: &[u8],
) -> Result<Vec<u8>, Unspecified> {
    let mut secret = [0; 32];
    let both = [b"WebPush: info\0", own, theirs];
    Salt::new(HKDF_SHA256, auth).extract(shared).expand(&both, Bytes(32))?.fill(&mut secret)?;
    let secret = Salt::new(HKDF_SHA256, salt).extract(&secret);
    let key = UnboundKey::from(secret.expand(&[b"Content-Encoding: aes128gcm\0"], &AES_128_GCM)?);
    let mut nonce = [0; 12];
    secret.expand(&[b"Content-Encoding: nonce\0"], Bytes(12))?.fill(&mut nonce)?;
    let mut text = text.to_vec();
    let nonce = Nonce::assume_unique_for_key(nonce);
    let long = LessSafeKey::new(key).open_in_place(nonce, Aad::empty(), &mut text)?.len();
    text.truncate(long);
    Ok(text)
}

/// A notification as `Notices.java` shows it.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Shows {
    /// One takes the place of an older one with the same.
    pub tag: String,
    pub title: String,
    pub body: String,
    /// Whether somebody waits for the person, which is a kind of its own in the settings of the phone.
    pub calls: bool,
    /// Where it leads: a conversation, or the limits when there is none, and the machine that it is on.
    pub thread: Option<String>,
    pub core: Option<String>,
}

/// What this one is called on the phone. All that ends in a conversation has one place, as only the last of it is news.
pub fn tag(id: &str, thread: Option<&str>) -> String {
    match thread {
        // Another machine has its own name before it.
        Some(_) if let Some(at) = id.find("request-") => id[at..].into(),
        Some(thread) => format!("thread-{thread}"),
        None => id.into(),
    }
}

/// What the core has to say. One that is newer may say more, which is left.
pub fn reads(text: &[u8], words: &Words) -> Option<Shows> {
    let note: Value = serde_json::from_slice(text).ok()?;
    let said = |name: &str| note[name].as_str().map(String::from);
    let (thread, id) = (said("threadId"), said("tag").unwrap_or_default());
    let percent = note["values"]["percent"].as_str().unwrap_or_default();
    let label = Label::deserialize(&note["label"]).ok().map(|label| match label {
        Label::Done => words.say(DONE).into(),
        Label::Failed => words.say(FAILED).into(),
        Label::NeedsYou => words.say(NEEDS_ANSWER).into(),
        Label::Connected => words.say(CONNECTED).into(),
        Label::LimitWeekly => words.fill(WEEKLY, percent),
        Label::LimitFiveHour => words.fill(FIVE_HOUR, percent),
    });
    Some(Shows {
        tag: tag(&id, thread.as_deref()),
        title: said("title").unwrap_or_else(|| "Boite".into()),
        body: label.or_else(|| said("body")).unwrap_or_default(),
        calls: matches!(note["kind"].as_str(), Some("approvals" | "questions")),
        thread,
        core: said("core"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 8291, whose other side is tried in `push/seal.rs` of the core.
    #[test]
    fn a_phone_opens_what_was_sealed_for_it_alone() {
        let own = Own {
            name: String::new(),
            sender: String::new(),
            secret: "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        };
        let mut sealed = BASE64
            .decode(
                "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6Tlz\
                 AC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
            )
            .unwrap();
        let public = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        assert_eq!(own.keys().unwrap().p256dh, public);
        assert_eq!(own.opens(&sealed).unwrap(), b"When I grow up, I want to be a watermelon");
        assert_eq!(Own::new("").unwrap().opens(&sealed), None);
        *sealed.last_mut().unwrap() ^= 1;
        assert_eq!(own.opens(&sealed), None);
        assert_eq!(own.opens(&sealed[..30]), None);
    }

    #[test]
    fn a_phone_is_named_with_the_only_shape_that_google_delivers_to() {
        assert_eq!(uuid([0; 16]), "00000000-0000-4000-8000-000000000000");
        assert_eq!(uuid([255; 16]), "ffffffff-ffff-4fff-bfff-ffffffffffff");
        let number = 0x5b0f_6a52_7f0e_0d31_1c39_0c4b_7f1f_2a10_u128.to_be_bytes();
        assert_eq!(uuid(number), "5b0f6a52-7f0e-4d31-9c39-0c4b7f1f2a10");
        let named = || Own::new("").unwrap().name;
        assert_ne!(named(), named());
    }

    #[test]
    fn a_notification_says_the_words_of_the_phone_and_leads_to_its_conversation() {
        let read = |text: &str, locale| reads(text.as_bytes(), Words::of(locale)).unwrap();
        let ends = r#"{"title":"Tidy the shelves","body":"Done","threadId":"thr_a","tag":"turn-trn_b","label":"done",
            "kind":"finished","badge":2,"core":"c","more":{"of":"a newer core"}}"#;
        let shown = Shows {
            tag: "thread-thr_a".into(),
            title: "Tidy the shelves".into(),
            body: "Terminé".into(),
            calls: false,
            thread: Some("thr_a".into()),
            core: Some("c".into()),
        };
        assert_eq!(read(ends, "fr-FR"), shown);
        // It is the one of a machine of the group, and has a word that this phone does not know.
        let asks = r#"{"title":"Tidy the shelves","body":"Which one first?","threadId":"thr_a",
            "tag":"0123456789abcdef:request-prm_c","label":"unheardOf","kind":"approvals"}"#;
        let shown = read(asks, "en-US");
        assert_eq!((shown.tag.as_str(), shown.body.as_str(), shown.calls), ("request-prm_c", "Which one first?", true));
        let limit = r#"{"title":"Limits","body":"Weekly limit: 9% left","threadId":null,"tag":"limit-a-b",
            "label":"limitWeekly","values":{"percent":"9"},"kind":"limits"}"#;
        let shown = read(limit, "en-US");
        assert_eq!(
            (shown.tag.as_str(), shown.body.as_str(), shown.thread),
            ("limit-a-b", "Weekly limit: 9% left", None)
        );
        assert_eq!(reads(b"nothing", Words::of("en")), None);
    }
}
