//! What the window asks of `android/java`, and what that one tells it: Android gives some things to nothing but Java.

use super::{keys, page, reader};
use crate::{dialogs, files::Given};
use jni::{
    Env, EnvUnowned, JValue, JavaVM,
    errors::{LogErrorAndDefault, Result},
    jni_sig, jni_str,
    objects::{JByteArray, JClass, JObject, JObjectArray, JString},
    refs::Global,
    sys::jint,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use winit::platform::android::activity::AndroidApp;

/// Where what a person saves is, as they are told.
const DOWNLOADS: &str = "Download";

static ACTIVITY: Mutex<Option<Arc<Global<JObject<'static>>>>> = Mutex::new(None);

/// Has what follows be asked of this activity.
#[expect(unsafe_code, reason = "Android gives its activity as a pointer")]
pub fn begin(app: &AndroidApp) -> Result<()> {
    JavaVM::singleton()?.attach_current_thread(|env| {
        // SAFETY: it is that of the activity for as long as `app` is, and is not deleted here.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let activity = env.new_global_ref(&activity)?;
        if let Ok(mut kept) = ACTIVITY.lock() {
            *kept = Some(Arc::new(activity));
        }
        Ok(())
    })
}

/// Nothing when the activity refuses, which leaves the window as it is.
fn ask<T>(asks: impl FnOnce(&mut Env, &JObject<'static>) -> Result<T>) -> Option<T> {
    // What takes its time holds nobody else.
    let activity = ACTIVITY.lock().ok()?.clone()?;
    JavaVM::singleton().ok()?.attach_current_thread(|env| asks(env, (*activity).as_ref())).ok()
}

/// Has the keyboard write in a field with this text, whose places are in halves of 32 bits as Java counts them. `had` is
/// the text that the window heard of last, when it is the same field.
pub fn field(kind: jint, (text, had): (&str, Option<&str>), (from, to): (jint, jint), serial: jint) {
    ask(|env, activity| {
        let text = JString::from_str(env, text)?;
        let had = had.map(|had| JString::from_str(env, had)).transpose()?;
        let none = JObject::null();
        let had: &JObject = had.as_ref().map_or(&none, AsRef::as_ref);
        let places = [JValue::Int(from), JValue::Int(to), JValue::Int(serial)];
        let given = [&[JValue::Int(kind), JValue::Object(&text), JValue::Object(had)][..], &places].concat();
        let about = jni_sig!("(ILjava/lang/String;Ljava/lang/String;III)V");
        env.call_method(activity, jni_str!("field"), about, &given).map(drop)
    });
}

/// Leaves the window for what was there before it.
pub fn goes() {
    ask(|env, activity| env.call_method(activity, jni_str!("goes"), jni_sig!("()V"), &[]).map(drop));
}

/// Says that the first picture is there.
pub fn drawn() {
    ask(|env, activity| env.call_method(activity, jni_str!("drawn"), jni_sig!("()V"), &[]).map(drop));
}

/// Whether what the bars are drawn over is light.
pub fn bars(light: bool) {
    let given = [JValue::Int(light.into())];
    ask(|env, activity| env.call_method(activity, jni_str!("bars"), jni_sig!("(I)V"), &given).map(drop));
}

pub fn lights(wanted: bool) {
    let given = [JValue::Int(wanted.into())];
    ask(|env, activity| env.call_method(activity, jni_str!("lights"), jni_sig!("(I)V"), &given).map(drop));
}

/// Has the system open an address.
pub fn follow(address: &str) {
    ask(|env, activity| {
        let address = JString::from_str(env, address)?;
        let given = [JValue::Object(&address)];
        env.call_method(activity, jni_str!("opens"), jni_sig!("(Ljava/lang/String;)V"), &given).map(drop)
    });
}

pub fn copies(text: &str) {
    ask(|env, activity| {
        let text = JString::from_str(env, text)?;
        let given = [JValue::Object(&text)];
        env.call_method(activity, jni_str!("copies"), jni_sig!("(Ljava/lang/String;)V"), &given).map(drop)
    });
}

/// What was copied, which the system gives to the window in front alone.
pub fn copied() -> String {
    let given = ask(|env, activity| {
        let text = env.call_method(activity, jni_str!("copied"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        let text = env.cast_local::<JString>(text)?;
        text.try_to_string(env)
    });
    given.unwrap_or_default()
}

/// Has a person choose files, which `dialogs::came` hears of. Says whether they were asked.
pub fn chooses(kind: &str, several: bool) -> bool {
    let asked = ask(|env, activity| {
        let kind = JString::from_str(env, kind)?;
        let given = [JValue::Object(&kind), JValue::Int(several.into())];
        env.call_method(activity, jni_str!("chooses"), jni_sig!("(Ljava/lang/String;I)V"), &given).map(drop)
    });
    asked.is_some()
}

/// The number that the phone gave to a file that [`saves`] put among the downloads. Another path is one of the machine
/// that the conversation is on.
fn number(file: &Path) -> Option<i64> {
    file.strip_prefix(DOWNLOADS).ok()?.parent()?.to_str()?.parse().ok()
}

/// Whether that file is still there.
pub fn keeps(file: &Path) -> bool {
    let asks = |number| {
        let given = [JValue::Long(number)];
        ask(|env, activity| env.call_method(activity, jni_str!("keeps"), jni_sig!("(J)Z"), &given)?.z())
    };
    number(file).and_then(asks).unwrap_or(false)
}

/// Where a file is, as a person knows it.
pub fn told(file: &Path) -> String {
    let name = file.file_name().filter(|_| number(file).is_some());
    name.map_or_else(|| file.into(), |name| Path::new(DOWNLOADS).join(name)).display().to_string()
}

/// Opens it, or shows the downloads.
pub fn views(file: &Path, shows: bool) {
    let Some(number) = number(file) else { return };
    let given = [JValue::Long(number), JValue::Int(shows.into())];
    ask(|env, activity| env.call_method(activity, jni_str!("views"), jni_sig!("(JI)V"), &given).map(drop));
}

/// Puts a file of this app among the downloads of the phone, where the person finds it, and says where it is there: with
/// the number that it has, for two of them can have had one name.
pub fn saves(file: &Path) -> io::Result<PathBuf> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let saved = ask(|env, activity| {
        let (path, name) = (JString::from_str(env, file.to_string_lossy())?, JString::from_str(env, &name)?);
        let given = [JValue::Object(&path), JValue::Object(&name)];
        let about = jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;");
        let saved = env.call_method(activity, jni_str!("saves"), about, &given)?.l()?;
        if saved.is_null() {
            return Ok(None);
        }
        env.cast_local::<JString>(saved)?.try_to_string(env).map(Some)
    });
    let _ = std::fs::remove_file(file);
    // The phone gives it another name when it has one of that name already.
    let saved = saved.flatten().ok_or(io::ErrorKind::PermissionDenied)?;
    Ok(Path::new(DOWNLOADS).join(saved))
}

/// How many letters are before a place in a text of Java.
fn letters(text: &str, halves: jint) -> usize {
    let mut before = 0;
    text.chars().take_while(|letter| (before < halves, before += letter.len_utf16() as jint).0).count()
}

/// The natives of `Main.java`, by the names that Java looks for.
#[expect(unsafe_code, reason = "Java finds them by their names")]
mod natives {
    use super::*;

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_written<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        text: JString<'a>,
        from: jint,
        to: jint,
        began: jint,
        ended: jint,
        serial: jint,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            let text = text.try_to_string(env)?;
            let at = |halves: jint| letters(&text, halves);
            let word = (began >= 0 && ended > began).then(|| at(began)..at(ended));
            let held = (at(from.min(to).max(0)), at(from.max(to).max(0)));
            keys::came(keys::Came::Written { text: text.chars().collect(), held, word, serial });
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_pressed(_: EnvUnowned, _: JClass, key: jint, serial: jint) {
        keys::came(keys::Came::Pressed(key, serial));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_typed<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        text: JString<'a>,
        serial: jint,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            keys::came(keys::Came::Typed(text.try_to_string(env)?, serial));
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
    }

    /// What a field has once what was written in it meanwhile is there too.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_both<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        had: JString<'a>,
        here: JString<'a>,
        written: JString<'a>,
    ) -> JString<'a> {
        let both = env.with_env(|env| -> Result<JString<'a>> {
            let [had, here, written] = [had, here, written].map(|text| text.try_to_string(env));
            JString::from_str(env, crate::composer::both(&had?, &here?, &written?))
        });
        both.resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_pasted<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        text: JString<'a>,
        serial: jint,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            keys::came(keys::Came::Pasted(text.try_to_string(env)?, serial));
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_around(
        _: EnvUnowned,
        _: JClass,
        left: jint,
        top: jint,
        right: jint,
        bottom: jint,
        typed: jint,
    ) {
        page::around([left, top, right, bottom], typed != 0);
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_looks(_: EnvUnowned, _: JClass, dark: jint) {
        page::is_dark(dark != 0);
    }

    /// Somebody reads the screen, from this view, or nobody does any more.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_heard<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        view: JObject<'a>,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            reader::over(env, &view);
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_rests(
        _: EnvUnowned,
        _: JClass,
        left: jint,
        top: jint,
        right: jint,
        bottom: jint,
    ) {
        reader::rests([left, top, right, bottom]);
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_leaves(_: EnvUnowned, _: JClass) {
        page::hides();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_returns(_: EnvUnowned, _: JClass) {
        page::returns();
    }

    /// There is a network again, whether the window is seen or not.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_reaches(_: EnvUnowned, _: JClass) {
        page::looks();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_back(_: EnvUnowned, _: JClass) {
        page::went();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_files<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        names: JObjectArray<'a, JString<'a>>,
        all: JObjectArray<'a, JByteArray<'a>>,
    ) {
        let hears = env.with_env(|env| -> Result<Vec<Given>> {
            let mut given = Vec::new();
            for at in 0..names.len(env)? {
                let name = names.get_element(env, at)?;
                let name = name.try_to_string(env)?;
                let bytes = all.get_element(env, at)?;
                given.push(if bytes.is_null() {
                    Given::Lost(name)
                } else {
                    Given::Bytes(name, env.convert_byte_array(&bytes)?)
                });
            }
            Ok(given)
        });
        dialogs::came(hears.resolve::<LogErrorAndDefault>());
    }
}
