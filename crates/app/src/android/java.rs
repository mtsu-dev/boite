//! What the window asks of `android/java`, and what that one tells it: Android gives some things to nothing but Java.

use super::{
    handed,
    handed::{MOST, weight},
    keys, page, push, reader,
    sealed::{self, Shows},
};
use crate::{dialogs, files::Given, notices::system, shown, texts::Text, words::Words};
use jni::{
    Env, EnvUnowned, JValue, JavaVM,
    errors::{LogErrorAndDefault, Result},
    jni_sig, jni_str,
    objects::{JByteArray, JClass, JObject, JString},
    refs::Global,
    strings::JNIStr,
    sys::jint,
};
use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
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

/// Has the window be drawn as often as the screen can for a while.
pub fn moves() {
    ask(|env, activity| env.call_method(activity, jni_str!("moves"), jni_sig!("()V"), &[]).map(drop));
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

/// Has the phone move under the finger as it does for all that a long press opens, unless the person turned that off.
pub fn taps() {
    ask(|env, activity| env.call_method(activity, jni_str!("taps"), jni_sig!("()V"), &[]).map(drop));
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

/// What the system does with a file among the downloads.
#[derive(Clone, Copy)]
pub enum Views {
    File,
    Downloads,
    /// Has the person choose the app that gets it.
    Send,
}

pub fn views(file: &Path, how: Views) {
    let Some(number) = number(file) else { return };
    let given = [JValue::Long(number), JValue::Int(how as jint)];
    ask(|env, activity| env.call_method(activity, jni_str!("views"), jni_sig!("(JI)V"), &given).map(drop));
}

pub fn sends(file: &Path) {
    views(file, Views::Send);
}

/// The same with a text.
pub fn says(text: &str) {
    if text.len() > LONG {
        let text = text.to_owned();
        std::thread::spawn(move || match shown::put("text.txt", text.as_bytes()) {
            Ok(file) => sends(&file),
            Err(problem) => page::say(&format!("a text was not given to another program: {problem}")),
        });
        return;
    }
    ask(|env, activity| {
        let text = JString::from_str(env, text)?;
        let given = [JValue::Object(&text)];
        env.call_method(activity, jni_str!("says"), jni_sig!("(Ljava/lang/String;)V"), &given).map(drop)
    });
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

/// Whether the phone has what brings notifications to an app that is closed.
pub fn carries() -> bool {
    ask(|env, activity| env.call_method(activity, jni_str!("carries"), jni_sig!("()Z"), &[])?.z()).unwrap_or(false)
}

/// Whether this app may show notifications.
pub fn may() -> bool {
    ask(|env, activity| env.call_method(activity, jni_str!("may"), jni_sig!("()Z"), &[])?.z()).unwrap_or(false)
}

/// Asks the person for that when they did not say yet, which `push::allowed` hears of.
pub fn allows() {
    let asked = ask(|env, activity| env.call_method(activity, jni_str!("allows"), jni_sig!("()V"), &[]).map(drop));
    if asked.is_none() {
        push::allowed(None);
    }
}

/// Has Google take what this core sends to the one with this name, which `push::reached` hears of, or take no more of it.
pub fn reaches(sender: &str, name: &str, gone: bool) {
    let asked = ask(|env, activity| {
        let (sender, name) = (JString::from_str(env, sender)?, JString::from_str(env, name)?);
        let given = [JValue::Object(&sender), JValue::Object(&name), JValue::Int(gone.into())];
        env.call_method(activity, jni_str!("reaches"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;I)V"), &given)
            .map(drop)
    });
    if asked.is_none() && !gone {
        push::reached(name, None);
    }
}

/// Gives a text to a method of the notifications.
fn notes(method: &'static JNIStr, what: &str) {
    ask(|env, activity| {
        let what = JString::from_str(env, what)?;
        env.call_method(activity, method, jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&what)]).map(drop)
    });
}

pub fn shows(notice: &Shows) {
    notes(jni_str!("shows"), &written(notice));
}

/// Takes the notification with this name away.
pub fn hides(tag: &str) {
    notes(jni_str!("hides"), tag);
}

/// The same for all that lead to this conversation.
pub fn seen(thread: &str) {
    notes(jni_str!("seen"), thread);
}

/// The same for what waited for an answer on this machine, but for these.
pub fn settles(core: &str, waiting: Option<&str>) {
    ask(|env, activity| {
        let core = JString::from_str(env, core)?;
        let waiting = waiting.map_or_else(|| Ok(JString::null()), |waiting| JString::from_str(env, waiting))?;
        let given = [JValue::Object(&core), JValue::Object(&waiting)];
        let about = jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V");
        env.call_method(activity, jni_str!("settles"), about, &given).map(drop)
    });
}

/// How many letters are before a place in a text of Java.
fn letters(text: &str, halves: jint) -> usize {
    let mut before = 0;
    text.chars().take_while(|letter| (before < halves, before += letter.len_utf16() as jint).0).count()
}

/// A notification as Java reads it.
fn written(notice: &Shows) -> String {
    serde_json::to_string(notice).unwrap_or_default()
}

fn text(env: &mut Env, given: &JString) -> Result<Option<String>> {
    if given.is_null() { Ok(None) } else { given.try_to_string(env).map(Some) }
}

/// More of a file than an agent is ever sent.
const LARGEST: usize = 64 << 20;
/// The letters that go to another program as they are: the system has no room for many more, and a file has.
const LONG: usize = 100_000;

thread_local! {
    /// What came of the file that this thread reads, and the ones it read that a person chose.
    static PART: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static FILES: RefCell<Vec<Given>> = const { RefCell::new(Vec::new()) };
}

/// The bytes of all threads that read, which are not among what waits yet.
static READING: AtomicUsize = AtomicUsize::new(0);

/// One more file that was read. Says whether another one is still wanted.
fn read(share: jint, file: Given) -> bool {
    if share == 0 {
        FILES.with_borrow_mut(|files| files.push(file));
        return true;
    }
    let bytes = weight(&file);
    let wanted = handed(|handed| {
        // It counts once.
        READING.fetch_sub(bytes, Relaxed);
        handed.gives(share, file)
    });
    page::wakes();
    wanted
}

/// The natives of `Main.java` and `Push.java`, by the names that Java looks for.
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
    extern "system" fn Java_dev_mtsu_boite_window_Main_allowed(_: EnvUnowned, _: JClass, is: jint) {
        push::allowed((is >= 0).then_some(is != 0));
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_reached<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        name: JString<'a>,
        given: JString<'a>,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            push::reached(&name.try_to_string(env)?, text(env, &given)?);
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
    }

    /// A notification was pressed, on a conversation or on the limits.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_leads<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        thread: JString<'a>,
        core: JString<'a>,
        tag: JString<'a>,
    ) {
        let hears = env.with_env(|env| -> Result<()> {
            system::leads(text(env, &thread)?, text(env, &core)?, text(env, &tag)?);
            Ok(())
        });
        hears.resolve::<LogErrorAndDefault>();
    }

    /// What Google brought to the one with this name, as the phone is to show it, given the folder of this app: its window
    /// may never have been there. Nothing when it was not sealed for this phone, and no text when the person reads there.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Push_opens<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        folder: JString<'a>,
        name: JString<'a>,
        sealed: JByteArray<'a>,
    ) -> JString<'a> {
        let opened = env.with_env(|env| -> Result<JString<'a>> {
            let (folder, name) = (folder.try_to_string(env)?, name.try_to_string(env)?);
            let sealed = env.convert_byte_array(&sealed)?;
            let own = page::own(Path::new(&folder), &name);
            match own.and_then(|(own, words)| sealed::reads(&own.opens(&sealed)?, words)) {
                Some(shows) if system::is_read(&shows) => JString::from_str(env, ""),
                Some(shows) => JString::from_str(env, written(&shows)),
                None => Ok(JString::null()),
            }
        });
        opened.resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_part<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        share: jint,
        part: JByteArray<'a>,
        had: jint,
    ) -> jint {
        let takes = env.with_env(|env| -> Result<jint> {
            // Whoever gives it can give one byte at a time: no more is copied than there is.
            let mut came = vec![0; had.max(0) as usize];
            part.get_region(env, 0, &mut came)?;
            let came: Vec<u8> = came.into_iter().map(i8::cast_unsigned).collect();
            Ok(PART.with_borrow_mut(|part| {
                // One that goes from there to what waits counts in one of them. Two can be read at once: the room is taken
                // as it is counted.
                let has_room = handed(|handed| {
                    let all = handed.weight() + READING.load(Relaxed) + came.len();
                    let wanted = share == 0 || handed.wants(share);
                    let has_room = wanted && part.len() + came.len() <= LARGEST && all <= MOST;
                    READING.fetch_add(if has_room { came.len() } else { 0 }, Relaxed);
                    has_room
                });
                if has_room {
                    part.extend_from_slice(&came);
                }
                has_room.into()
            }))
        });
        takes.resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_file<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        share: jint,
        name: JString<'a>,
        whole: jint,
    ) -> jint {
        let wanted = env.with_env(|env| -> Result<jint> {
            // Another app can say anything, and it is laid out in one line.
            let (name, bytes) = (shown::cut(&name.try_to_string(env)?, 128), PART.take());
            if whole == 1 {
                return Ok(read(share, Given::Bytes(name, bytes)).into());
            }
            READING.fetch_sub(bytes.len(), Relaxed);
            Ok(read(share, Given::Lost(name)).into())
        });
        wanted.resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_files(_: EnvUnowned, _: JClass) {
        let files = FILES.take();
        READING.fetch_sub(files.iter().map(weight).sum(), Relaxed);
        dialogs::came(files);
    }

    /// Hears that another app gave something.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_begins<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        text: JString<'a>,
        files: jint,
        rest: jint,
        cut: jint,
    ) -> jint {
        let begins = env.with_env(|env| -> Result<jint> {
            let text = text.try_to_string(env)?;
            let files = (files.max(0) as usize, rest.max(0) as usize);
            let share = handed(|handed| {
                let is_alone = !handed.waits();
                let share = handed.begins(text, files, cut == 1);
                if is_alone { -share } else { share }
            });
            page::wakes();
            Ok(share)
        });
        begins.resolve::<LogErrorAndDefault>()
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_mtsu_boite_window_Main_waits(_: EnvUnowned, _: JClass) -> jint {
        handed(|handed| handed.waits()).into()
    }
}
