//! What names the keys under X11. A light desktop comes without it, and no window opens there then: the package has one
//! of its own, for a system that has none. An update brings nothing else with it, so it cannot ask for it.

use libloading::os::unix::{Library, RTLD_GLOBAL, RTLD_NOW};
use std::{env, ffi::OsStr, mem};

/// Those of the package (`KEYS` in `package/bundle.ts`), each after what it needs. The window asks for the last one.
const OWN: [&str; 3] = ["libxkbcommon.so.0", "libxcb-xkb.so.1", "libxkbcommon-x11.so.0"];
const FOLDER: &str = "lib/Boite/keys";

/// Before the window opens: whoever asks for a library by its name is given the one that is loaded.
pub fn bring() {
    if load(OWN[2]) {
        return;
    }
    let program = env::current_exe().unwrap_or_default();
    let Some(folder) = program.ancestors().nth(2).map(|root| root.join(FOLDER)) else { return };
    // Without them the window says itself what is missing.
    let _ = OWN.iter().all(|name| load(folder.join(name)));
}

/// Loads a library for as long as the program runs. A name alone is that of the system.
#[expect(unsafe_code, reason = "a library may run anything as it is loaded")]
fn load(file: impl AsRef<OsStr>) -> bool {
    // SAFETY: these run nothing as they are loaded, and are those that the window would load.
    unsafe { Library::open(Some(file), RTLD_NOW | RTLD_GLOBAL) }.map(mem::forget).is_ok()
}
