//! The authenticators of a page, which are not there: those that refuse, and those that lend it a passkey of the
//! person.

use crate::{tab::Tab, wire::Session};
use anyhow::{Context, Result, anyhow, bail};
use api::browser::{MadePasskey, Passkey, PasskeyRequest};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;

/// How each authenticator says it is reached: Chrome asks only those that a site names. `cable` is a phone.
const WAYS: [&str; 5] = ["internal", "usb", "nfc", "ble", "cable"];
pub(super) const SETS_WITHIN: Duration = Duration::from_secs(5);

/// Authenticators that hold nothing and know nobody. Chrome drops them with any session of the page.
pub fn refuse_all(session: &Session) {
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
    pub(super) async fn lend(&self, passkey: Option<&Passkey>) -> Result<Vec<Value>> {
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
    pub(super) async fn made(&self, lenders: &[Value], id: &str, request: &PasskeyRequest) -> Result<MadePasskey> {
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

/// Chrome writes bytes in one base64, a person's passkeys come in the other.
pub fn standard(text: &str) -> String {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).map(|bytes| STANDARD.encode(bytes)).unwrap_or_default()
}

pub fn url_safe(text: &str) -> String {
    STANDARD.decode(text).map(|bytes| URL_SAFE_NO_PAD.encode(bytes)).unwrap_or_default()
}
