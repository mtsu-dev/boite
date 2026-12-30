//! What the window asks of `android/java`, and what that one tells it: Android gives some things to nothing but Java.

use super::{keys, page};
use crate::{dialogs, files::Given};
use jni::{
    Env, EnvUnowned, JValue, JavaVM,
    errors::{LogErrorAndDefault, Result},
    jni_sig, jni_str,
    objects::{JByteArray, JClass, JObject, JObjectArray, JString},
    refs::Global,
    sys::jint,
};
use std::sync::Mutex;
use winit::platform::android::activity::AndroidApp;

static ACTIVITY: Mutex<Option<Global<JObject<'static>>>> = Mutex::new(None);

/// Has what follows be asked of this activity.
#[expect(unsafe_code, reason = "Android gives its activity as a pointer")]
pub fn begin(app: &AndroidApp) -> Result<()> {
    JavaVM::singleton()?.attach_current_thread(|env| {
        // SAFETY: it is that of the activity for as long as `app` is, and is not deleted here.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let activity = env.new_global_ref(&activity)?;
        if let Ok(mut kept) = ACTIVITY.lock() {
            *kept = Some(activity);
        }
        Ok(())
    })
}

/// Nothing when the activity refuses, which leaves the window as it is.
fn ask<T>(asks: impl FnOnce(&mut Env, &JObject<'static>) -> Result<T>) -> Option<T> {
    let activity = ACTIVITY.lock().ok()?;
    let activity = activity.as_ref()?;
    JavaVM::singleton().ok()?.attach_current_thread(|env| asks(env, activity.as_ref())).ok()
}

/// Has the keyboard write in a field with this text, whose places are in halves of 32 bits as Java counts them.
pub fn field(kind: jint, text: &str, (from, to): (jint, jint), serial: jint) {
    ask(|env, activity| {
        let text = JString::from_str(env, text)?;
        let given = [JValue::Int(kind), JValue::Object(&text), JValue::Int(from), JValue::Int(to), JValue::Int(serial)];
        env.call_method(activity, jni_str!("field"), jni_sig!("(ILjava/lang/String;III)V"), &given).map(drop)
    });
}

/// Leaves the window for what was there before it.
pub fn goes() {
    ask(|env, activity| env.call_method(activity, jni_str!("goes"), jni_sig!("()V"), &[]).map(drop));
}

/// Says that the first picture is there.
pub fn drawn() {
    ask(|env, activity| env.call_method(activity, jni_str!("reportFullyDrawn"), jni_sig!("()V"), &[]).map(drop));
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

/// Has a person choose files, which `dialogs::came` hears of.
pub fn chooses(kind: &str, several: bool) {
    ask(|env, activity| {
        let kind = JString::from_str(env, kind)?;
        let given = [JValue::Object(&kind), JValue::Int(several.into())];
        env.call_method(activity, jni_str!("chooses"), jni_sig!("(Ljava/lang/String;I)V"), &given).map(drop)
    });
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
    extern "system" fn Java_dev_mtsu_boite_window_Main_pressed(_: EnvUnowned, _: JClass, key: jint) {
        keys::came(keys::Came::Pressed(key));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_pasted<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        text: JString<'a>,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            keys::came(keys::Came::Pasted(text.try_to_string(env)?));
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

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_leaves(_: EnvUnowned, _: JClass) {
        page::hides();
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_returns(_: EnvUnowned, _: JClass) {
        page::returns();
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
        let mut given = Vec::new();
        let hears = env.with_env(|env| -> Result<()> {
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
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
        dialogs::came(given);
    }
}
