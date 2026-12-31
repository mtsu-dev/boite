//! What a page asks its browser for, to be told of what happens once it is closed (`page/window.html`).

use crate::texts::Text;
use api::push::Subscription;
use js_sys::{Promise, Reflect};
use wasm_bindgen::{JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    /// What this page lacks for it: `https`, `push`, or nothing.
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn lacks() -> String;
    /// Asks the person, then the push service of the browser: where this device is reached, as JSON.
    #[wasm_bindgen(js_namespace = ["window", "boite"], js_name = wake)]
    fn asks(key: &str) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite"])]
    pub fn sleep();
}

pub const NONE: Text = Text(
    "This browser does not support push here. On iPhone, add Boite to the Home Screen and open it from its icon.",
    "Ce navigateur ne gère pas les notifications push ici. Sur iPhone, ajoutez Boite à l'écran d'accueil et ouvrez-le depuis son icône.",
);

/// Where this device is reached, or why it is not: `denied` when the person said no.
pub fn wake(key: &str) -> impl Future<Output = Result<Subscription, String>> + use<> {
    // Safari lets a page ask only while the finger that asked for it is heard.
    let asked = asks(key);
    async {
        let given = JsFuture::from(asked).await.map_err(|why| said(&why))?;
        serde_json::from_str(&given.as_string().unwrap_or_default()).map_err(|error| error.to_string())
    }
}

fn said(why: &JsValue) -> String {
    Reflect::get(why, &"message".into()).ok().and_then(|said| said.as_string()).unwrap_or_default()
}
