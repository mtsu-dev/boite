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
/// Whether those that nobody opened yet are kept as well. Not in a browser, which may give a page little room.
pub const AHEAD: bool = false;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = read)]
    fn read_from(name: &str) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = write)]
    fn write_to(name: &str, bytes: Vec<u8>) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = forget)]
    fn forget_all(name: &str);
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = remove)]
    fn remove_all(name: &str) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = names)]
    fn names_in(folder: &str) -> Promise;
    #[wasm_bindgen(js_namespace = ["window", "boite", "vault"], js_name = holds)]
    fn hold(name: &str) -> Promise;
}

/// Nothing when there is no such file, which one that cannot be read is not.
pub async fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let read = JsFuture::from(read_from(&path.display().to_string())).await.map_err(failed)?;
    Ok((!read.is_falsy()).then(|| Uint8Array::new(&read).to_vec()))
}

fn failed(why: JsValue) -> Error {
    let said = why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message()));
    Error::other(said.unwrap_or_else(|| format!("{why:?}")))
}

/// Of what is kept beside it, the oldest goes when there is too much.
pub async fn write(path: &Path, bytes: Vec<u8>) -> Result<()> {
    let written = JsFuture::from(write_to(&path.display().to_string(), bytes)).await;
    written.map(drop).map_err(failed)
}

/// No other tab is at a file for as long as this is there.
pub struct Lock(Option<Function>);

impl Lock {
    /// Not when another tab sleeps with it, which is not waited for.
    pub const fn is_held(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(ends) = self.0.take() {
            let _ = ends.call0(&JsValue::NULL);
        }
    }
}

pub async fn lock(path: &Path) -> Lock {
    let ends = JsFuture::from(hold(&path.display().to_string())).await;
    Lock(ends.ok().and_then(|ends| ends.dyn_into::<Function>().ok()))
}

/// What is in a folder, by name.
pub async fn names(folder: &Path) -> Vec<String> {
    let all = JsFuture::from(names_in(&folder.display().to_string())).await.map(|all| js_sys::Array::from(&all));
    let all = all.into_iter().flat_map(|all| all.iter().filter_map(|one| one.as_string()).collect::<Vec<_>>());
    let inside = |one: String| Some(Path::new(&one).strip_prefix(folder).ok()?.iter().next()?.to_str()?.to_string());
    let mut names: Vec<_> = all.filter_map(inside).collect();
    names.dedup();
    names
}

/// The same for one file, when it matters that it is no more there.
pub async fn remove(file: &Path) -> Result<()> {
    let removed = JsFuture::from(remove_all(&file.display().to_string())).await;
    removed.map(drop).map_err(failed)
}

/// With all that is in it, for a folder.
pub fn forget(path: &Path) {
    forget_all(&path.display().to_string());
}
