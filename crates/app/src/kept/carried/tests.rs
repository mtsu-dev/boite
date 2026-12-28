//! `whole.json` is a copy as the app leaves it, with something under each key. `@FOLDER@` is the folder of the core, `@TWICE@`
//! the same in a text that is in a text, and `@PLAIN@` the same as it is.

use super::*;
use crate::{
    backdrop::Scenery,
    desk::material::Material,
    experiments::Experiment,
    habits::{Control, Side, Start},
    kept::{Cold, Cursor, Language, Tone, Width},
    theme::palettes::Role,
    words::Hours,
};
use api::{ProjectId, core::CoreInfo, push::Kind, threads::PermissionMode};
use serde_json::json;

const WHOLE: &str = include_str!("whole.json");

/// A folder where the app left this, for as long as the test.
struct Left(PathBuf);

impl Left {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("boite-carried-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn with(self, copy: &str) -> Self {
        fs::write(self.0.join(FILE), copy).unwrap();
        self
    }

    fn whole(&self) -> Value {
        let folder = self.0.display().to_string();
        let within = |text: &str| Value::from(text).to_string().trim_matches('"').to_string();
        let once = within(&folder);
        let twice = within(&once);
        let own = |text: &str| text.replace("@FOLDER@", &once).replace("@TWICE@", &twice).replace("@PLAIN@", &folder);
        let mut copy: Value = serde_json::from_str(WHOLE).unwrap();
        let choices = copy["choices"].as_object().unwrap().iter();
        let choices = choices.map(|(key, text)| (own(key), Value::from(own(text.as_str().unwrap()))));
        copy["choices"] = Value::Object(choices.collect());
        copy
    }

    fn read(&self) -> Kept {
        let (kept, wrong) = Kept::read(&self.0);
        assert!(wrong.is_none());
        kept
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(letter: &str) -> ProjectId {
    format!("prj_{}", letter.repeat(20)).parse().unwrap()
}

fn conversation(letter: &str) -> ThreadId {
    format!("thr_{}", letter.repeat(20)).parse().unwrap()
}

fn core(id: &str, name: &str, folder: &str) -> CoreInfo {
    serde_json::from_value(json!({
        "version": "", "protocolVersion": 1, "features": {}, "coreId": id, "hostname": name, "os": "linux",
        "channel": "stable", "pid": 1, "startedAt": 0, "now": 0, "endpoint": { "host": "", "port": 1 },
        "dataDir": folder, "trace": null,
    }))
    .unwrap()
}

#[test]
fn everything_is_where_the_window_keeps_it() {
    let left = Left::new("whole");
    let copy = left.whole().to_string();
    let left = left.with(&copy);
    let kept = left.read();

    let look = &kept.look;
    assert_eq!(
        (look.language, look.theme, look.accent, look.hours),
        (Language::French, Tone::Grain, 5, Hours::TwentyFour)
    );
    assert_eq!((look.width, look.zoom, look.cursor, look.hides_bars), (Width::Wide, 110, Cursor::Block, false));
    let dark = look.dark.unwrap();
    assert_eq!((dark.of(Role::Ink), dark.of(Role::Frame)), (0xf0_f0_f0, 0x08_08_08));
    let details = serde_json::to_value(dark).unwrap()["details"].clone();
    assert_eq!((&details[4], &details[5]), (&json!(0x30_30_30), &Value::Null), "a colour that is none costs itself");
    assert!(look.light.is_none());
    assert_eq!((look.font.as_deref(), look.mono.as_deref()), (Some("IBM Plex Sans"), Some("JetBrains Mono")));
    assert!(look.backdrop == Scenery::Silk && look.glass == Material::Mica && kept.presence.projects);

    assert_eq!((kept.wide, kept.hidden, kept.pinned), (Some(352.0), true, true));
    let display = kept.display;
    assert!(display.recent && display.done && display.own_order && display.group_working && display.group_idle);
    assert_eq!((display.only, &*kept.order), (Some(project("b")), &[project("b"), project("a")][..]));
    assert_eq!(kept.folded.iter().collect::<Vec<_>>(), [&project("a")], "those of another machine stay out");

    assert_eq!((&*kept.mochi_order, kept.mode), (&["/one".to_string()][..], Some(PermissionMode::Plan)));

    let habits = &kept.habits;
    assert!(habits.settled && habits.start == Start::Drafts && habits.panel == Side::Changes);
    assert_eq!(habits.hidden.0, [Control::Terminal, Control::Browser, Control::Trace]);
    assert!(kept.experiments.is_on(Experiment::Categories) && kept.experiments.is_on(Experiment::DraftBackdrop));
    assert!(!kept.experiments.is_on(Experiment::Design));
    assert!(kept.cold == Cold::Compact && !kept.spelling.on && !kept.voice.enabled && !kept.notices.on);
    assert_eq!(kept.notices.muted, [Kind::Finished, Kind::Limits]);
    assert!(kept.toured == crate::welcome::TOUR && kept.hushed);

    let loft = json!([{ "core": "core-attic", "name": "Loft", "address": "wss://attic.example:7337" }]);
    assert_eq!(json!(kept.unlisted), loft);

    let parts = serde_json::to_value(&kept).unwrap();
    let one = conversation("a");
    assert_eq!(parts["panel"]["ways"], json!({ "split": true, "wrap": false, "ignore": true }));
    let tabs = json!({ "open": true, "surfaces": ["changes", { "file": "src/main.rs" }, "agents"], "at": 1 });
    assert_eq!((&parts["panel"]["of"], &parts["panel"]["wide"]), (&json!([[one, tabs]]), &json!(512.0)));
    let deck = json!({ "open": true, "tabs": [{ "panes": [[1, 0.25], [3, 0.75]], "stacked": true }], "at": 3 });
    assert_eq!((&parts["shells"]["of"], &parts["shells"]["tall"]), (&json!([[one, deck]]), &json!(340.0)));

    let tab = |core: &str, letter: &str| json!({ "core": core, "thread": conversation(letter) });
    let all = [tab("", "a"), tab("core-attic", "c")];
    assert_eq!(parts["tabs"], json!({ "all": all, "last": all[1] }), "one of a machine that nobody knows stays out");
    let mut tabs = kept.tabs.clone();
    tabs.are_of("own");
    assert_eq!(json!(tabs.all()), json!([tab("own", "a"), all[1]]));

    let aside: Value = serde_json::from_slice(&fs::read(left.0.join("window-aside.json")).unwrap()).unwrap();
    assert_eq!(aside, json!({ one.as_str(): "Set aside in one", "drafts": "Set aside in a draft" }));
    let typed = crate::panel::Typed::new(&left.0);
    assert_eq!(typed.of(one, "notes/été.txt").lock().text, "Never saved");
    assert_eq!(fs::read_to_string(left.0.join(FILE)).unwrap(), copy, "the app may still be used");
}

#[test]
fn what_waits_for_the_core_is_there_until_it_is_placed() {
    let left = Left::new("waits");
    let copy = left.whole().to_string();
    let left = left.with(&copy);
    left.read();
    let mut carried = Carried::read(&left.0);
    let boxes = carried.boxes();
    let said: Vec<_> = boxes.iter().map(|left| (&*left.key.id, &*left.text, left.waited.len())).collect();
    let one = conversation("a");
    assert_eq!(said, [("a-draft", "A new one", 0), (one.as_str(), "Newer words", 1)], "the core had the others");
    let draft = boxes[0].draft.as_ref().unwrap();
    assert!(draft.worktree && draft.project_id == Some(project("a")));

    let core = core("own", "atelier", &left.0.display().to_string());
    let name = carried.named(&core).unwrap();
    assert_eq!((&*name.name, &*name.icon), ("Bench", "laptop"));
    assert!(carried.named(&core).is_none());
    assert_eq!(carried.archives(), [(project("b").to_string(), true)]);
    assert_eq!(carried.latest(), Some(project("a")));
    carried.write().unwrap();

    // What is of another machine, or has no place here, is as the app stored it.
    let mut after = Carried::read(&left.0);
    assert!(after.boxes().is_empty() && after.archives().is_empty() && after.named(&core).is_none());
    assert!(after.latest().is_none());
    for key in ["boite.envs", "boite.core"] {
        assert!(after.take(key).is_some(), "{key}");
    }
    let attic = after.rest.values().filter(|text| text.contains("attic") || text.contains("Of the")).count();
    assert!(after.rest.values().any(|text| text.contains("In the attic")) && attic > 2);
}

#[test]
fn what_is_of_another_machine_is_placed_once_it_answers() {
    let left = Left::new("theirs");
    let copy = left.whole().to_string();
    let left = left.with(&copy);
    let mut kept = left.read();
    let mut carried = Carried::read(&left.0);
    let (attic, there) = (core("core-attic", "attic", "/srv/boite"), conversation("c"));

    // One that nobody knows takes nothing.
    let other = core("another", "cave", "/srv/other");
    let who = carried.who(&other, &|_| false);
    carried.show_there(&who, &mut kept);
    carried.aside_there(&who, |_| panic!("nothing is of it"));
    assert!(carried.later_there(&who).is_empty() && carried.boxes_there(&who).is_empty());
    assert!(carried.latest_there(&who).is_none() && !carried.is_placed());

    let who = carried.who(&attic, &|_| false);
    assert_eq!(carried.later_there(&who), ["boite@3.0.0"]);
    assert_eq!(carried.latest_there(&who), Some(project("c")));
    assert_eq!(carried.later(is_local), ["app@3.0.0"], "what is of this computer waits for it");
    let boxes = carried.boxes_there(&who);
    assert_eq!(
        boxes.iter().map(|left| (&*left.key.id, &*left.text)).collect::<Vec<_>>(),
        [(there.as_str(), "In the attic")]
    );
    carried.aside_there(&who, |_| false);
    let mut texts = BTreeMap::new();
    carried.aside_there(&who, |all| {
        texts = all;
        true
    });
    assert_eq!(texts, BTreeMap::from([(there.to_string(), "Of the attic".to_string())]), "it waits until it is kept");
    carried.show_there(&who, &mut kept);
    assert!(kept.folded.contains(&project("c")) && kept.folded.contains(&project("a")));
    assert_eq!(kept.order, ["b", "c", "a"].map(project));
    let parts = serde_json::to_value(&kept).unwrap();
    let of: Vec<_> = parts["panel"]["of"].as_array().unwrap().iter().map(|one| one[0].clone()).collect();
    assert_eq!(of, [json!(there), json!(conversation("a"))]);
    carried.write().unwrap();
    let after = Carried::read(&left.0);
    let names = ["boite.envs", "boite.core", "boite.machine-profiles"];
    let waits = after.rest.iter().filter(|(key, _)| !names.contains(&&***key));
    let waits: Vec<_> = waits.filter(|(key, text)| key.contains("attic") || text.contains("attic")).collect();
    assert!(waits.is_empty(), "{waits:?}");
}

#[test]
fn a_wrong_value_costs_nothing_else() {
    let left = Left::new("wrong");
    let mut copy = left.whole();
    for (at, (_, text)) in copy["choices"].as_object_mut().unwrap().iter_mut().enumerate() {
        *text = [json!("{\"version\":1,\"threads\":4,\"hidden\":7,\"on\""), json!(7), json!("[[],{},null,\"\"]")]
            [at % 3]
            .clone();
    }
    copy["choices"]["boite.zoom"] = json!("125%");
    copy["choices"]["boite.clock"] = json!("x".repeat(LONGEST + 1));
    copy["choices"]["boite.locale"] = json!("fr");
    let left = left.with(&copy.to_string());
    let kept = left.read();
    assert_eq!((kept.look.language, kept.look.zoom, kept.look.hours), (Language::French, 100, Hours::System));
    assert!(kept.look.theme == Tone::System && kept.look.accent == crate::theme::ACCENT && kept.notices.on);
    let mut carried = Carried::read(&left.0);
    assert!(carried.boxes().is_empty() && carried.archives().is_empty());
}

#[test]
fn a_copy_that_is_cut_gives_what_is_whole() {
    let left = Left::new("cut");
    let whole = left.whole().to_string();
    // In the middle of a letter too.
    let cut = whole.find("\"boite.locale\"").unwrap() + 18;
    let left = left.with(&whole[..cut]);
    let kept = left.read();
    assert!(kept.look.accent == 5 && kept.look.hours == Hours::TwentyFour);
    assert!(kept.look.language == Language::System && kept.look.theme == Tone::System);

    for copy in ["", "{", "{\"version\":2,\"choices\":{\"boite.locale\":\"fr\"}}", "[]"] {
        fs::write(left.0.join(FILE), copy).unwrap();
        let kept = left.read();
        // The name of the window is made on the spot.
        assert!(kept == Kept { app: kept.app.clone(), ..Kept::default() }, "{copy}");
    }
}

/// The app before had every hue; the window has seven, and shows the very one that was chosen until another is.
#[test]
fn the_accent_keeps_its_very_hue() {
    let copy = |hue: &str| json!({ "version": 1, "choices": { "boite.accent-hue": hue } }).to_string();
    let left = Left::new("hue").with(&copy("300"));
    let mut kept = left.read();
    assert_eq!((kept.look.accent, kept.look.own_hue()), (crate::theme::ACCENT, Some(300)));
    let accent = crate::theme::Theme::hued(true, 300).accent;
    assert_eq!(accent.to_array(), [190, 154, 251, 255], "what a browser makes of oklch(75.5% 0.141 300)");
    // A window that was opened before took the nearest alone.
    fs::write(left.0.join(super::super::FILE), r#"{"look":{"accent":1}}"#).unwrap();
    assert_eq!(left.read().look.own_hue(), Some(300));
    kept.look.accent = 3;
    assert_eq!(kept.look.own_hue(), None, "another choice takes its place");
    let ours = Left::new("our hue").with(&copy("295"));
    assert_eq!(ours.read().look.own_hue(), None);
}

#[test]
fn the_machine_the_app_opened_on_comes_first_and_the_categories_are_folded_by_their_names() {
    let left = Left::new("order");
    let copy = left.whole().to_string();
    let left = left.with(&copy);
    let is_so = |kept: &Kept| {
        let order: Vec<_> = kept.machine_order.as_ref().unwrap().iter().map(|one| &*one.core).collect();
        assert_eq!(order, ["core-attic", ""], "then this computer");
        assert!(["", "garden"].iter().all(|name| kept.shut.contains(*name)), "{:?}", kept.shut);
    };
    is_so(&left.read());
    // A window before this one took neither with it: what it wrote is made whole once.
    fs::write(left.0.join("window.json"), r#"{ "shut": ["cat_1"] }"#).unwrap();
    let mut kept = left.read();
    is_so(&kept);
    assert!(kept.shut.remove("cat_1") && kept.shut.remove("garden"));
    kept.write(&left.0).unwrap();
    assert!(!left.read().shut.contains("garden"), "it was opened since");
}

#[test]
fn what_was_folded_and_ordered_is_kept_where_a_machine_has_another_name_since() {
    let left = Left::new("renamed");
    let copy = left.whole().to_string();
    let left = left.with(&copy);
    let mut kept = left.read();
    let mut carried = Carried::read(&left.0);
    let renamed = core("another", "cave", "/srv/other");
    let mut who = carried.who(&renamed, &|_| false);
    who.projects = [project("c")].into();
    carried.show_there(&who, &mut kept);
    assert!(kept.folded.contains(&project("c")));
    assert_eq!(kept.order, ["b", "c", "a"].map(project));
}

#[test]
fn it_is_read_once() {
    let left = Left::new("once");
    let copy = left.whole().to_string();
    let left = left.with(&copy);
    let mut kept = left.read();
    kept.look.language = Language::English;
    kept.write(&left.0).unwrap();
    assert!(left.read() == kept);
}
