//! The passkeys a page asks for. A browser with no window shows nobody the dialog of one, so that its page waited for
//! minutes: a script in the page (`passkeys.js`) holds what it asks until somebody answers. What no script holds, as a
//! frame asks it, meets authenticators that refuse at once.

use crate::{
    kit::Evaluated,
    tab::{Page, Tab},
    wire::Session,
};
use anyhow::{Context, Result, anyhow, bail};
use api::browser::{MadePasskey, PASSKEY_WAITS_MS, Passkey, PasskeyDecision, PasskeyKind, PasskeyRequest, PasskeyUser};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashSet, pin::pin, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

const SCRIPT: &str = include_str!("passkeys.js");
/// How each authenticator says it is reached: Chrome asks only those that a site names. `cable` is a phone.
const WAYS: [&str; 5] = ["internal", "usb", "nfc", "ble", "cable"];
const SETS_WITHIN: Duration = Duration::from_secs(5);
/// Longer than the page gives Chrome to sign (`GOES`).
const GOES_WITHIN: Duration = Duration::from_secs(20);
const ALLOWED: usize = 64;
/// How long after the wait of the core that of the page ends by itself.
const BACKSTOP_MS: u64 = 10_000;

/// A request that waits, and how its page is answered.
pub struct Asks {
    pub request: PasskeyRequest,
    number: u64,
    channel: String,
}

/// What the script says a page asks for.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Heard {
    n: u64,
    /// The page gave up.
    #[serde(default)]
    gone: bool,
    kind: Option<PasskeyKind>,
    #[serde(default)]
    origin: String,
    #[serde(default)]
    rp_id: String,
    #[serde(default)]
    timeout_ms: f64,
    #[serde(default)]
    allowed: Vec<String>,
    rp_name: Option<String>,
    user: Option<PasskeyUser>,
}

/// How a page went on with its answer.
#[derive(Deserialize)]
struct Settled {
    ok: bool,
    error: Option<String>,
    id: Option<String>,
}

/// Has the page wait for its passkeys, before its first script runs.
pub fn hold(session: &Session, key: &str) {
    refuse_all(session);
    let source = format!("({SCRIPT})({}, {});", json!(key), PASSKEY_WAITS_MS + BACKSTOP_MS);
    let script = json!({ "source": source, "runImmediately": true });
    drop(session.send("Page.addScriptToEvaluateOnNewDocument", script));
}

/// Authenticators that hold nothing and know nobody. Chrome drops them with any session of the page.
fn refuse_all(session: &Session) {
    drop(session.send("WebAuthn.enable", json!({ "enableUI": false })));
    for way in WAYS {
        drop(session.send("WebAuthn.addVirtualAuthenticator", authenticator(way, false)));
    }
}

fn authenticator(way: &str, knows: bool) -> Value {
    json!({ "options": {
        "protocol": "ctap2", "transport": way, "hasResidentKey": true, "hasUserVerification": true,
        "isUserVerified": knows, "automaticPresenceSimulation": true,
    } })
}

async fn set(session: &Session, method: &str, params: Value) -> Result<Value> {
    timeout(SETS_WITHIN, session.ask(method, params)).await.unwrap_or_else(|_| Err(anyhow!("no answer")))
}

impl Tab {
    /// Refuses again what no script holds, after a session of the page ended.
    pub(crate) async fn refuse_passkeys(self: Arc<Self>) {
        let _turn = self.passkeys.lock().await;
        refuse_all(&self.session);
    }

    /// Hears what a document asks for, until another takes its place.
    pub(crate) async fn hear_passkeys(self: Arc<Self>, document: u64, origin: String) {
        let mut page = self.page.subscribe();
        let over = page.wait_for(|page| page.lost.is_some() || page.document != document);
        tokio::select! {
            _ = over => {}
            () = self.listen(&origin) => {}
        }
    }

    async fn listen(self: &Arc<Self>, origin: &str) {
        let Some(channel) = self.claim().await else { return };
        loop {
            let mut next = pin!(self.on(&channel, "next", vec![]));
            let said = loop {
                let left = self.page().asks.as_ref().map(|asks| (asks.request.id.clone(), left(&asks.request)));
                let late = async {
                    match left {
                        Some((id, left)) => (sleep(left).await, id).1,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    said = &mut next => break said,
                    id = late => self.refuse(&id).await,
                }
            };
            // The document is gone, or it says what the script never does.
            let Ok(said) = said else { return };
            let heard = said.as_str().and_then(|text| serde_json::from_str::<Heard>(text).ok());
            if let Some(heard) = heard {
                self.asked(heard, origin, &channel).await;
            }
        }
    }

    /// The channel of the document. A page that replaced `get` answers with something else: what it asks then goes to
    /// Chrome, once nobody heard it.
    async fn claim(&self) -> Option<String> {
        let asked = format!(
            "globalThis.CredentialsContainer && CredentialsContainer.prototype.get.call(navigator.credentials, undefined, {})",
            json!(self.key)
        );
        let answer = self.session.wait::<Value>("Runtime.evaluate", json!({ "expression": asked })).await.ok()?;
        let is_ours = answer["result"]["className"] == "Object";
        answer["result"]["objectId"].as_str().filter(|_| is_ours).map(Into::into)
    }

    async fn on(&self, channel: &str, function: &str, args: Vec<Value>) -> Result<Value> {
        let args: Vec<_> = args.into_iter().map(|value| json!({ "value": value })).collect();
        let asked = json!({
            "objectId": channel, "functionDeclaration": format!("function (...args) {{ return this.{function}(...args) }}"),
            "arguments": args, "awaitPromise": true, "returnByValue": true,
        });
        let answer: Evaluated = self.session.wait("Runtime.callFunctionOn", asked).await?;
        Ok(answer.read()?.value())
    }

    async fn asked(self: &Arc<Self>, heard: Heard, origin: &str, channel: &str) {
        let is_it = |page: &Page| page.asks.as_ref().is_some_and(|asks| asks.number == heard.n && asks.channel == channel);
        if heard.gone {
            self.ends_asking(is_it);
            return;
        }
        let number = heard.n;
        let request = request(heard, origin, api::Time::now().0).filter(|_| self.page().asks.is_none());
        let Some(request) = request else {
            let _ = timeout(SETS_WITHIN, self.on(channel, "answer", vec![number.into(), false.into()])).await;
            return;
        };
        let asks = Asks { request, number, channel: channel.into() };
        self.change(|page| {
            page.asks = Some(asks);
            true
        });
    }

    fn ends_asking(self: &Arc<Self>, is_it: impl FnOnce(&Page) -> bool) -> Option<Asks> {
        let mut asks = None;
        self.change(|page| {
            asks = is_it(page).then(|| page.asks.take()).flatten();
            asks.is_some()
        });
        self.uses.send_replace(tokio::time::Instant::now());
        asks
    }

    async fn refuse(self: &Arc<Self>, id: &str) {
        if let Some(asks) = self.ends_asking(|page| page.asks.as_ref().is_some_and(|asks| asks.request.id == id)) {
            self.say_no(&asks).await;
        }
    }

    async fn say_no(&self, asks: &Asks) {
        let _ = timeout(SETS_WITHIN, self.on(&asks.channel, "answer", vec![asks.number.into(), false.into()])).await;
    }

    /// Answers the request that waits: refuses it, signs in with one of `passkeys`, or has a passkey made, whose key
    /// is then told once and kept nowhere.
    pub async fn answer_passkey(
        self: &Arc<Self>,
        id: &str,
        decision: PasskeyDecision,
        passkeys: &[Passkey],
    ) -> Result<Value> {
        let gone = || anyhow!("passkey request {id} no longer waits; browser passkey status lists those that do");
        let request = self.page().asks.as_ref().map(|asks| asks.request.clone());
        let request = request.filter(|request| request.id == id).with_context(gone)?;
        let lent = match (decision, request.kind) {
            (PasskeyDecision::Use, PasskeyKind::Get) => Some(chosen(&request, passkeys)?),
            (PasskeyDecision::Create, PasskeyKind::Create) | (PasskeyDecision::Cancel | PasskeyDecision::Status, _) => None,
            (_, PasskeyKind::Get) => bail!("passkey request {id} signs in: answer it with use or cancel"),
            (_, PasskeyKind::Create) => bail!("passkey request {id} makes a passkey: answer it with create or cancel"),
        };
        let is_it = |page: &Page| page.asks.as_ref().is_some_and(|asks| asks.request.id == id);
        let asks = self.ends_asking(is_it).with_context(gone)?;
        if !matches!(decision, PasskeyDecision::Use | PasskeyDecision::Create) {
            self.say_no(&asks).await;
            return Ok(json!({ "ok": true, "cancelled": true }));
        }
        let _turn = self.passkeys.lock().await;
        let done = self.go_on(&asks, lent).await;
        drop(self.session.send("WebAuthn.disable", json!({})));
        refuse_all(&self.session);
        done
    }

    /// Lends the page authenticators that know their user, and lets it go on to Chrome.
    async fn go_on(&self, asks: &Asks, lent: Option<Passkey>) -> Result<Value> {
        let (request, id) = (&asks.request, &asks.request.id);
        let lenders = match self.lend(lent.as_ref()).await {
            Ok(lenders) => lenders,
            Err(error) => {
                self.say_no(asks).await;
                let what = if lent.is_some() { "passkey given" } else { "authenticators" };
                bail!(
                    "Chrome refused the {what} ({error:#}), so passkey request {id} was refused; the page may offer \
                     another way in"
                )
            }
        };
        let went = timeout(GOES_WITHIN, self.on(&asks.channel, "answer", vec![asks.number.into(), true.into()])).await;
        let settled = went.ok().and_then(Result::ok).and_then(|said| serde_json::from_value::<Settled>(said).ok());
        let settled = settled.unwrap_or(Settled { ok: false, error: None, id: None });
        if !settled.ok {
            let what = if lent.is_some() { "sign-in" } else { "registration" };
            let why = match settled.error.as_deref() {
                Some("gone") => "the page leaving",
                why => why.unwrap_or("no answer"),
            };
            bail!("the page's passkey {what} failed with {why}");
        }
        if let Some(lent) = lent {
            return Ok(json!({ "ok": true, "credentialId": lent.credential_id, "rpId": request.rp_id }));
        }
        let made = self.made(&lenders, &settled.id.unwrap_or_default(), request).await?;
        Ok(json!({ "ok": true, "passkey": made }))
    }

    async fn lend(&self, passkey: Option<&Passkey>) -> Result<Vec<Value>> {
        let session = &self.session;
        // Chrome would let one that refuses answer.
        set(session, "WebAuthn.disable", json!({})).await?;
        set(session, "WebAuthn.enable", json!({ "enableUI": false })).await?;
        let mut lenders = vec![];
        for way in WAYS {
            match set(session, "WebAuthn.addVirtualAuthenticator", authenticator(way, true)).await {
                Ok(made) => lenders.push(made["authenticatorId"].clone()),
                // A window keeps the one it was opened with.
                Err(error) if error.to_string().contains("only supports one internal authenticator") => {}
                Err(error) => return Err(error),
            }
        }
        let Some(passkey) = passkey else { return Ok(lenders) };
        let mut credential = json!({
            "credentialId": standard(&passkey.credential_id), "rpId": passkey.rp_id,
            "privateKey": standard(&passkey.private_key), "signCount": passkey.sign_count.unwrap_or_default(),
            "isResidentCredential": passkey.user_handle.is_some(),
        });
        if let Some(user) = &passkey.user_handle {
            credential["userHandle"] = standard(user).into();
        }
        for lender in &lenders {
            let given = json!({ "authenticatorId": lender, "credential": credential });
            let refused = || format!("the browser refused passkey {}", passkey.credential_id);
            set(session, "WebAuthn.addCredential", given).await.with_context(refused)?;
        }
        Ok(lenders)
    }

    /// The passkey that the page had made, with its key.
    async fn made(&self, lenders: &[Value], id: &str, request: &PasskeyRequest) -> Result<MadePasskey> {
        #[derive(Deserialize)]
        struct Held {
            credentials: Vec<Credential>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Credential {
            credential_id: String,
            private_key: String,
            rp_id: Option<String>,
            user_handle: Option<String>,
            sign_count: u32,
            is_resident_credential: bool,
        }
        for lender in lenders {
            let held = set(&self.session, "WebAuthn.getCredentials", json!({ "authenticatorId": lender })).await?;
            let Held { credentials } = serde_json::from_value(held)?;
            let Some(made) = credentials.into_iter().find(|made| url_safe(&made.credential_id) == id) else { continue };
            let user = request.user.as_ref();
            return Ok(MadePasskey {
                passkey: Passkey {
                    credential_id: id.into(),
                    rp_id: made.rp_id.unwrap_or_else(|| request.rp_id.clone()),
                    private_key: url_safe(&made.private_key),
                    user_handle: made.user_handle.filter(|user| !user.is_empty()).map(|user| url_safe(&user)),
                    sign_count: Some(made.sign_count),
                },
                discoverable: made.is_resident_credential,
                rp_name: request.rp_name.clone().filter(|name| !name.is_empty()),
                user_name: user.map(|user| user.name.clone()),
                user_display_name: user.map(|user| user.display_name.clone()),
            });
        }
        bail!(
            "the site registered passkey {id}, but the browser did not hand its key over: remove it from the account, \
             or sign in another way"
        )
    }
}

fn left(request: &PasskeyRequest) -> Duration {
    Duration::from_millis((request.until - api::Time::now().0).max(0) as u64)
}

/// Chrome writes bytes in one base64, a person's passkeys come in the other.
fn standard(text: &str) -> String {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).map(|bytes| STANDARD.encode(bytes)).unwrap_or_default()
}

fn url_safe(text: &str) -> String {
    STANDARD.decode(text).map(|bytes| URL_SAFE_NO_PAD.encode(bytes)).unwrap_or_default()
}

/// What a page asks for, when `origin`, which Chrome says it is of, may ask for that: a page can say that it is any
/// site.
fn request(heard: Heard, origin: &str, now: i64) -> Option<PasskeyRequest> {
    let kind = heard.kind?;
    let host = origin.split_once("://")?.1;
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    let site = heard.rp_id.to_lowercase();
    let is_of = !site.is_empty() && (host == site || host.strip_suffix(&site).is_some_and(|rest| rest.ends_with('.')));
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    let is_id = |id: &String| (1..=1366).contains(&id.len()) && id.bytes().all(plain);
    if heard.origin != origin || !is_of || heard.allowed.len() > ALLOWED || !heard.allowed.iter().all(is_id) {
        return None;
    }
    let least = if heard.timeout_ms > 0.0 { heard.timeout_ms as u64 } else { PASSKEY_WAITS_MS };
    let signs_in = kind == PasskeyKind::Get;
    let id = api::random::<12>("").map(|letter| char::from_digit(u32::from(letter) % 16, 16).unwrap_or('0'));
    Some(PasskeyRequest {
        id: format!("pk-{}", id.iter().collect::<String>()),
        tab_id: String::new(),
        kind,
        rp_id: site,
        origin: origin.into(),
        since: now,
        until: now + least.min(PASSKEY_WAITS_MS) as i64,
        allowed: signs_in.then_some(heard.allowed),
        user: heard.user.filter(|_| !signs_in),
        rp_name: heard.rp_name.filter(|_| !signs_in),
    })
}

/// The first passkey that a sign-in takes: one of its site that it names, or that says whose it is when it names none.
fn chosen(request: &PasskeyRequest, passkeys: &[Passkey]) -> Result<Passkey> {
    let allowed: HashSet<_> = request.allowed.iter().flatten().map(|id| standard(id)).collect();
    let fits = |passkey: &&Passkey| {
        let is_named = if allowed.is_empty() {
            passkey.user_handle.is_some()
        } else {
            allowed.contains(&standard(&passkey.credential_id))
        };
        passkey.rp_id.to_lowercase() == request.rp_id && is_named
    };
    let need = match allowed.len() {
        0 => "with the userHandle a sign-in that names no credential needs".into(),
        count => format!("with one of the {count} credential ids it names"),
    };
    let found = passkeys.iter().find(fits).with_context(|| {
        let (count, site) = (passkeys.len(), &request.rp_id);
        format!("none of the {count} passkeys given is for {site} {need}; the request still waits")
    })?;
    // Chrome knows a passkey by the name of its site as it is written.
    Ok(Passkey { rp_id: request.rp_id.clone(), ..found.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_asks_for_its_own_site_alone() {
        let heard = json!({ "n": 1, "kind": "get", "origin": "https://accounts.example", "rpId": "example", "timeoutMs": 0 });
        let of = |changes: Value, origin: &str| {
            let mut heard = heard.clone();
            for (name, value) in changes.as_object().unwrap() {
                heard[name] = value.clone();
            }
            request(serde_json::from_value(heard).unwrap(), origin, 1000).map(|request| request.until)
        };
        let own = "https://accounts.example";
        assert_eq!(of(json!({}), own), Some(121_000));
        assert_eq!(of(json!({ "timeoutMs": 30_000 }), own), Some(31_000));
        assert_eq!(of(json!({ "origin": "https://accounts.example:8443" }), "https://accounts.example:8443"), Some(121_000));
        for (changes, origin) in [
            (json!({}), "https://shop.test"),
            (json!({ "rpId": "other.example" }), own),
            (json!({ "rpId": "counts.example" }), own),
            (json!({ "rpId": "" }), own),
            (json!({ "allowed": ["a+b"] }), own),
        ] {
            assert_eq!(of(changes.clone(), origin), None, "{changes} {origin}");
        }
    }
}
