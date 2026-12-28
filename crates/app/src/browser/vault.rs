//! The same for a page, in the database of its browser: there is more room than in its storage, and it is sealed with a
//! key that no script can read. Without HTTPS there is no such key, and nothing is kept.

use js_sys::{Function, Promise, Uint8Array};
use std::{
    io::{Error, Result},
    path::Path,
};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;

/// The core that served this page can be away as any other machine.
pub const OWN: Option<&str> = Some("home");
/// A phone goes where there is no network, and is read there.
pub const TALKS: bool = true;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = read)]
    fn read_from(name: &str) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = write)]
    fn write_to(name: &str, bytes: Vec<u8>) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = forget)]
    fn forget_all(name: &str);
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = holds)]
    fn hold(name: &str) -> Promise;
}

/// Nothing when there is no such file, which one that cannot be read is not.
pub async fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let read = JsFuture::from(read_from(&path.display().to_string())).await.map_err(failed)?;
    Ok((!read.is_falsy()).then(|| Uint8Array::new(&read).to_vec()))
}

fn failed(why: JsValue) -> Error {
    Error::other(format!("{why:?}"))
}

/// Of what is kept beside it, the oldest goes when there is too much.
pub async fn write(path: &Path, bytes: Vec<u8>) -> Result<()> {
    let written = JsFuture::from(write_to(&path.display().to_string(), bytes)).await;
    written.map(drop).map_err(failed)
}

/// Does this while no other tab is at the same file.
pub async fn alone<T>(path: &Path, job: impl Future<Output = T>) -> T {
    let ends = JsFuture::from(hold(&path.display().to_string())).await;
    let done = job.await;
    if let Some(ends) = ends.ok().and_then(|ends| ends.dyn_into::<Function>().ok()) {
        let _ = ends.call0(&JsValue::NULL);
    }
    done
}

/// With all that is in it, for a folder.
pub fn forget(path: &Path) {
    forget_all(&path.display().to_string());
}
