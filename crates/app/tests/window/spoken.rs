//! What a person says is written, whatever happens around the box meanwhile.

use super::{
    Core, Window,
    early::slow,
    programs::codex_on,
    update::Site,
    voice::{Listener, hears, speech},
};
use api::{accounts, composer, gateway, projects, providers, threads};
use egui::{Key, Modifiers, RawInput, ViewportId, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};

impl Window<'_> {
    /// All that runs of a window while it is minimized.
    fn hide(&mut self) {
        let mut hidden = RawInput::default();
        hidden.viewports.entry(ViewportId::ROOT).or_default().minimized = Some(true);
        let ctx = self.harness.ctx.clone();
        let app = self.harness.state_mut();
        let _ = ctx.run_logic(&hidden, |ctx| eframe::App::logic(app, ctx, &mut eframe::Frame::_new_kittest()));
        self.harness.step();
    }

    /// Begins, and says something, which is then in the box.
    fn dictate(&mut self) {
        let before = self.text();
        self.click("Dictate");
        self.until("words", |window| {
            let field = window.query_by_role(Role::MultilineTextInput);
            field.and_then(|field| field.value()).is_some_and(|text| text != before)
        });
        self.see("Finish dictation");
    }

    /// The panel takes all of the page, and the box with it.
    fn covers(&mut self) {
        self.click("Maximize the panel");
        self.until("no box", |window| window.query_by_role(Role::MultilineTextInput).is_none());
        self.harness.run_steps(3);
    }
}

#[test]
fn a_page_over_the_box_ends_it_and_the_words_are_there() {
    if !hears("spoken::a_page_over_the_box_ends_it_and_the_words_are_there", Some(speech(2))) {
        return;
    }
    let Some(core) = Core::start("over") else { return };
    core.conversation("The bikes", "Hello");
    core.conversation("The shed", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    window.dictate();
    // Another conversation has its own box, where nothing of it is written.
    window.click("The shed");
    window.see("Worked for");
    window.until("the end of it", |window| window.query_by_label("Dictate").is_some());
    assert_eq!(window.text(), "");
    window.click("The bikes");
    window.until("the words", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().as_deref() == Some("What I said"))
    });
}

#[test]
fn a_minimized_window_records_nobody_and_a_name_is_still_written() {
    if !hears("spoken::a_minimized_window_records_nobody_and_a_name_is_still_written", Some(speech(2))) {
        return;
    }
    let Some(core) = Core::start("minimized") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    window.dictate();
    window.key(Modifiers::NONE, Key::F2);
    window.harness.run_steps(2);
    window.hide();
    window.see("Dictate");
    assert_eq!(window.text(), "What I said");
    // The keyboard is where the person had it.
    window.harness.event(egui::Event::Text("The red bikes".into()));
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.see("The red bikes");
    assert_eq!(window.text(), "What I said");
}

#[test]
fn it_goes_on_over_a_panel_that_covers_the_box() {
    if !hears("spoken::it_goes_on_over_a_panel_that_covers_the_box", Some(speech(20))) {
        return;
    }
    let Some(core) = Core::start("maximized") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    window.click("Panel");
    window.see("Open a panel");
    window.dictate();
    let goes_on = |window: &Window| window.harness.query_by_label("Finish dictation").is_some();
    for size in [vec2(1280.0, 800.0), vec2(800.0, 700.0)] {
        window.harness.set_size(size);
        window.covers();
        assert!(goes_on(&window), "{size} covered");
        window.click("Restore the panel");
        window.has_written("What I said");
        assert!(goes_on(&window), "{size} restored");
    }
    // It ends where the person is, and the words are in the box.
    window.covers();
    window.click("Finish dictation");
    window.gone("Discard recording");
    window.click("Restore the panel");
    window.see("Dictate");
    assert_eq!(window.text(), "What I said");
    // Nobody is recorded who does not see it.
    window.dictate();
    window.covers();
    window.hide();
    window.gone("Discard recording");
    window.click("Restore the panel");
    window.see("Dictate");
    assert_eq!(window.text(), "What I said What I said");
    // Why it failed is said where the person is.
    listener.says("");
    window.click("Dictate");
    window.see("Finish dictation");
    window.covers();
    window.click("Finish dictation");
    window.see("No speech was detected");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("No speech was detected");
}

#[test]
fn a_diagram_over_all_of_the_window_ends_it() {
    if !hears("spoken::a_diagram_over_all_of_the_window_ends_it", Some(speech(20))) {
        return;
    }
    let Some(core) = Core::start("enlarged") else { return };
    core.conversation("The map", "```mermaid\nflowchart LR\n  a[Map] --> b[Show]\n```\n\nIt is drawn");
    Listener::ready(&core).says("What I said");
    let mut window = core.window();
    window.click("The map");
    window.see("Retry this answer");
    window.dictate();
    window.click("Enlarge");
    window.gone("Discard recording");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Dictate");
    assert_eq!(window.text(), "What I said");
}

#[test]
fn enter_sends_nothing_while_a_person_speaks() {
    if !hears("spoken::enter_sends_nothing_while_a_person_speaks", Some(speech(20))) {
        return;
    }
    let Some(core) = Core::start("enter") else { return };
    core.conversation("The bikes", "/slow 60000\nThis takes an hour");
    Listener::ready(&core).says("What I say");
    let mut window = core.window();
    window.click("The bikes");
    window.see("Stop");
    window.write("After that");
    window.see("Edit this waiting message: After that");
    window.dictate();
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    window.see("Edit this waiting message: After that");
    window.see("Finish dictation");
}

#[test]
fn it_goes_on_in_the_conversation_that_was_just_created() {
    if !hears("spoken::it_goes_on_in_the_conversation_that_was_just_created", Some(speech(20))) {
        return;
    }
    let Some((core, said)) = slow("created") else { return };
    let path = core.folder.join("site").display().to_string();
    let params = projects::AddParams { path, name: None };
    core.runtime.block_on(core.client.call::<projects::Add>(&params)).unwrap();
    Listener::ready(&core).says("What I say");
    let mut window = core.window();
    window.see("Start a conversation in");
    window.write("A first subject");
    window.dictate();
    fs::write(said, "").unwrap();
    window.until("the answer", |window| window.query_all_by_label_contains("A first subject").count() > 2);
    window.click("Finish dictation");
    window.see("Dictate");
    assert_eq!(window.text(), "What I say");
}

/// Two machines, and a window where a new conversation begins on the first.
fn attic(name: &str) -> Option<(Core, Core, Listener)> {
    let (core, other) = (Core::start(name)?, Core::paced(&format!("{name}-other"), 0)?);
    core.joins(&other);
    core.calls(&other, "Attic");
    core.rests(core.conversation("Here", "Hello from here"));
    other.quiet("Cellar", 0);
    let listener = Listener::ready(&core);
    Some((core, other, listener))
}

impl Window<'_> {
    fn begins(&mut self) {
        // Before the projects are there, it would begin in none of them.
        self.until("the other machine", |window| {
            ["Cellar", "No conversations"].iter().any(|name| window.query_all_by_label_contains(name).next().is_some())
        });
        self.click("New conversation");
        self.see("Project: site");
    }

    /// Has what is in the box go to the project of the other machine.
    fn goes_to_the_attic(&mut self) {
        self.click("Project: site");
        self.until("the machines", |window| window.query_by_role(Role::TextInput).is_some());
        self.harness.run_steps(2);
        self.harness.get_by_role(Role::TextInput).type_text("attic cellar");
        self.harness.step();
        self.key(Modifiers::NONE, Key::Enter);
    }
}

#[test]
fn it_ends_before_the_draft_goes_to_another_machine() {
    if !hears("spoken::it_ends_before_the_draft_goes_to_another_machine", Some(speech(20))) {
        return;
    }
    let Some((core, _other, listener)) = attic("handed-said") else { return };
    listener.says("What I said");
    let mut window = core.window();
    window.begins();
    window.dictate();
    // The words are the person's from here on, and the rest of what is said follows them.
    window.at_the_box();
    window.key(Modifiers::NONE, Key::Backspace);
    window.has_written("What I sai What I said");
    listener.says("");
    window.goes_to_the_attic();
    window.see("Project: Cellar");
    window.has_written("What I sai What I said");
}

#[test]
fn a_draft_that_waits_for_it_goes_once_it_is_given_up() {
    if !hears("spoken::a_draft_that_waits_for_it_goes_once_it_is_given_up", Some(speech(20))) {
        return;
    }
    let Some((core, _other, listener)) = attic("handed-quiet") else { return };
    listener.says_nothing_yet();
    let mut window = core.window();
    window.begins();
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Look at this");
    window.click("Dictate");
    window.see("Finish dictation");
    let start = Instant::now();
    window.until("a second of it", |_| start.elapsed() > Duration::from_secs(1));
    window.goes_to_the_attic();
    window.gone("Finish dictation");
    window.see("Project: site");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Project: Cellar");
    window.has_written("Look at this");
}

/// The proxy of the subscriptions says that the model of this agent hears. Nothing was said in its conversation.
fn listens(core: &Core, site: &Site) {
    let models = json!({ "data": [{ "id": "gpt-6", "input_modalities": ["text", "audio"] }] });
    site.put("/v1/models", models.to_string());
    let proxy = json!({ "enabled": true, "kind": "cliproxyapi", "baseUrl": site.address("/v1"), "dashboardUrl": site.address("/") });
    core.does::<gateway::Configure>(json!({ "subscriptionProxy": proxy }));
    let path = core.folder.join("site").display().to_string();
    let project = core.does::<projects::Add>(json!({ "path": path })).id;
    let accounts = core.does::<accounts::List>(json!({}));
    let account = accounts.iter().find(|account| account.provider_id == "codex").unwrap().id;
    core.does::<providers::Probe>(json!({ "providerId": "codex", "accountId": account, "refresh": true }));
    core.does::<threads::Create>(json!({
        "projectId": project, "providerId": "codex", "accountId": account, "model": "gpt-6", "title": "The song",
    }));
}

#[test]
fn a_model_that_hears_gets_the_sound_itself() {
    if !hears("spoken::a_model_that_hears_gets_the_sound_itself", Some(speech(20))) {
        return;
    }
    let site = Site::open();
    let Some(core) = codex_on("raw", site.address("").replace("http://", "")) else { return };
    listens(&core, &site);
    fs::write(core.folder.join("data/window.json"), r#"{ "toured": 8, "experiments": ["rawAudio"] }"#).unwrap();
    let mut window = core.window();
    window.click("The song");
    window.click("Record a voice note");
    window.see("Recording a voice note");
    let start = Instant::now();
    window.until("a second of it", |_| start.elapsed() > Duration::from_millis(1500));
    window.click("Stop and attach voice note");
    // It is heard before it goes, and nothing of it is written.
    window.click("Play: Voice note");
    window.see("Pause: Voice note");
    assert_eq!(window.text(), "");
    window.until("the file in what the core keeps", |_| {
        let page = serde_json::to_string(&core.does::<composer::ListPage>(json!({}))).unwrap();
        page.contains("voice-note-") && page.contains("audio/wav")
    });
    window.press("Remove Voice note");
    // The same model is given words once the person prefers that.
    window.page("Voice");
    window.flip("Raw audio");
    window.click("Back to conversations");
    window.see("Dictate");
}
