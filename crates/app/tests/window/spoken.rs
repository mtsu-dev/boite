//! What a person says is written, whatever happens around the box meanwhile.

use super::{
    Core, Window,
    early::slow,
    programs::codex_on,
    update::Site,
    voice::{Listener, hears, hears_fast, plain_speech, speech},
};
use api::{accounts, composer, gateway, projects, providers, speech::Engine, threads};
use egui::{Event, ImeEvent, Key, Modifiers, RawInput, ViewportId, accesskit::Role, vec2};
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

    /// The same after what is in the box.
    fn dictate_anew(&mut self, listener: &Listener, words: &str) {
        listener.says(words);
        self.dictate();
    }

    /// The panel takes all of the page, and the box with it.
    fn covers(&mut self) {
        self.click("Maximize the panel");
        self.until("no box", |window| window.query_by_role(Role::MultilineTextInput).is_none());
        self.harness.run_steps(3);
    }

    /// Whether the microphone is open, for which a phone keeps its screen lit.
    fn records(&self) -> bool {
        self.harness.state().records(&self.harness.ctx)
    }
}

#[test]
fn it_goes_on_wherever_the_person_goes() {
    if !hears("spoken::it_goes_on_wherever_the_person_goes", Some(speech(40))) {
        return;
    }
    let Some(core) = Core::start("over") else { return };
    core.conversation("The bikes", "Hello");
    core.conversation("The shed", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    assert!(!window.records());
    window.dictate();
    assert!(window.records());
    // Another conversation has its own box, where nothing of it is written.
    window.click("The shed");
    window.see("Worked for");
    window.see("Finish dictation");
    window.see("Written in The bikes");
    assert!(window.records());
    // Nobody gives it up by a key that means something else there.
    window.key(Modifiers::NONE, Key::Escape);
    listener.says("What I said there");
    // A page has no box at all.
    window.page("Voice");
    window.see("Written in The bikes");
    window.see("Finish dictation");
    assert!(window.records());
    window.click("Written in The bikes");
    window.see("Worked for");
    window.has_written("What I said there");
    window.gone("Written in The bikes");
    window.see("Finish dictation");
    // It can end where the person is.
    window.click("The shed");
    window.see("Written in The bikes");
    listener.says("All that I said");
    window.click("Finish dictation");
    window.see("Dictate");
    window.gone("Written in The bikes");
    assert_eq!(window.text(), "");
    window.click("The bikes");
    window.has_written("All that I said");
    // So does what went wrong with it.
    window.dictate_anew(&listener, "And then");
    window.click("The shed");
    window.see("Written in The bikes");
    listener.fails();
    window.click("Finish dictation");
    // What is still to be written needs nobody to speak.
    assert!(!window.records());
    window.see("Retry transcription");
    listener.says("And then more");
    window.click("Retry transcription");
    window.see("Dictate");
    assert_eq!(window.text(), "");
    window.click("The bikes");
    window.has_written("All that I said And then more");
}

#[test]
fn it_says_anywhere_why_no_words_come_and_ends_with_its_conversation() {
    if !hears("spoken::it_says_anywhere_why_no_words_come_and_ends_with_its_conversation", Some(speech(60))) {
        return;
    }
    let Some(core) = Core::start("wordless") else { return };
    let bikes = core.conversation("The bikes", "Hello");
    core.conversation("The shed", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    window.dictate();
    window.click("The shed");
    window.see("Written in The bikes");
    listener.fails();
    window.see("Boite starts it again and keeps listening");
    window.see("Finish dictation");
    listener.says("What I said there");
    window.until("the end of that", |window| window.query_all_by_label_contains("keeps listening").next().is_none());
    window.see("Finish dictation");
    core.call::<threads::Remove>(json!({ "threadId": bikes }));
    window.gone("Written in The bikes");
    window.gone("Discard recording");
    window.see("Dictate");
    assert_eq!(window.text(), "");
}

#[test]
fn what_was_said_for_this_machine_goes_to_no_provider_by_itself() {
    if !hears("spoken::what_was_said_for_this_machine_goes_to_no_provider_by_itself", Some(speech(40))) {
        return;
    }
    let Some(core) = Core::start("provider") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    window.dictate();
    // Other settings of the same machine: the end waits to know them, and has all of it.
    listener.says("All that I said");
    listener.set(&core, Engine::Local);
    window.click("Finish dictation");
    window.see("Dictate");
    assert_eq!(window.text(), "All that I said");
    window.dictate_anew(&listener, "And then");
    listener.set(&core, Engine::Api);
    window.see("Voice uses an API provider now.");
    window.see("Retry transcription");
    window.gone("Finish dictation");
    assert_eq!(window.text(), "All that I said And then");
}

#[test]
fn words_that_come_while_a_letter_is_chosen_are_written_at_the_end() {
    // It closes by itself after two minutes without a voice, in ten seconds.
    if !hears_fast(
        "spoken::words_that_come_while_a_letter_is_chosen_are_written_at_the_end",
        Some(plain_speech(35)),
        15,
    ) {
        return;
    }
    let Some(core) = Core::start("chosen") else { return };
    core.conversation("The bikes", "Hello");
    Listener::ready(&core).counts();
    let mut window = core.window();
    window.ready();
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.dictate();
    let heard = |window: &Window| window.text().split(' ').filter_map(|count| count.parse::<u32>().ok()).sum::<u32>();
    let first = heard(&window);
    window.harness.event(Event::Ime(ImeEvent::Preedit { text: "d".into(), active_range_chars: None }));
    window.until("its end", |window| window.query_by_label("Dictate").is_some());
    assert!(first < 35_000 && heard(&window) >= 35_000, "{first} then {}", window.text());
}

#[test]
fn it_ends_with_the_voice_itself_and_with_a_try_of_the_microphone() {
    if !hears("spoken::it_ends_with_the_voice_itself_and_with_a_try_of_the_microphone", Some(speech(40))) {
        return;
    }
    let Some(core) = Core::start("voiceless") else { return };
    core.conversation("The bikes", "Hello");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.ready();
    window.dictate();
    // One microphone is open at a time.
    window.page("Voice");
    window.see("Written in The bikes");
    window.click("Test microphone");
    window.gone("Written in The bikes");
    window.see("Speak to check the level");
    window.click("Stop test");
    window.click("Back to conversations");
    window.has_written("What I said");
    window.dictate_anew(&listener, "And more");
    window.page("Voice");
    window.see("Written in The bikes");
    window.flip("Voice notes and dictation");
    window.gone("Written in The bikes");
    window.click("Back to conversations");
    window.has_written("What I said And more");
    assert!(window.harness.query_by_label("Dictate").is_none());
}

#[test]
fn it_goes_on_for_longer_than_a_model_hears_at_once() {
    // Two minutes and a half, in eight seconds. Two minutes without a voice close the microphone after that.
    if !hears_fast("spoken::it_goes_on_for_longer_than_a_model_hears_at_once", Some(plain_speech(150)), 20) {
        return;
    }
    let Some(core) = Core::start("long") else { return };
    core.conversation("The bikes", "Hello");
    Listener::ready(&core).counts();
    let mut window = core.window();
    window.ready();
    let start = Instant::now();
    window.click("Dictate");
    window.see("Finish dictation");
    window.gone("Finish dictation");
    let took = start.elapsed().as_millis() * 20;
    window.see("Dictate");
    // Each moment was heard for the last time once: no more than what was said, and no piece longer than what the core
    // takes.
    let text = window.text();
    let parts: Vec<u32> = text.split(' ').map(|count| count.parse().unwrap()).collect();
    assert!(parts.len() > 1 && parts.iter().all(|part| *part <= 120_000), "{text}");
    assert!((145_000..=took).contains(&parts.iter().sum::<u32>().into()), "{text} of {took}");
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
    window.harness.event(Event::Text("The red bikes".into()));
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
fn it_goes_on_under_what_takes_all_of_the_window() {
    if !hears("spoken::it_goes_on_under_what_takes_all_of_the_window", Some(speech(30))) {
        return;
    }
    let Some(core) = Core::start("enlarged") else { return };
    core.conversation("The map", "```mermaid\nflowchart LR\n  a[Map] --> b[Show]\n```\n\nIt is drawn");
    let listener = Listener::ready(&core);
    listener.says("What I said");
    let mut window = core.window();
    window.click("The map");
    window.see("Retry this answer");
    window.dictate();
    window.click("Enlarge");
    window.until("the diagram", |window| window.query_by_label("Close").is_some());
    listener.says("What I said of it");
    window.has_written("What I said of it");
    window.see("Discard recording");
    // Escape is about what is over all else.
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Close");
    window.see("Finish dictation");
    window.click("Enlarge");
    window.until("the diagram", |window| window.query_by_label("Close").is_some());
    // The pill is above it, and ends it there. The button of the box is under it.
    window.press("Finish dictation");
    window.gone("Discard recording");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Dictate");
    assert_eq!(window.text(), "What I said of it");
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
fn it_goes_on_while_the_person_is_on_another_machine() {
    if !hears("spoken::it_goes_on_while_the_person_is_on_another_machine", Some(speech(40))) {
        return;
    }
    let Some((core, other, listener)) = attic("away-said") else { return };
    other.rests(other.conversation("There", "Hello from there"));
    listener.says("What I said");
    let mut window = core.window();
    window.see("There");
    window.click("Here");
    window.see("Retry this answer");
    window.dictate();
    window.click("There");
    window.see("Hello from there");
    window.see("Written in Here");
    assert!(window.records());
    listener.says("What I said from there");
    // What goes with the page that is open there does nothing to it.
    window.page("Voice");
    window.see("Written in Here");
    window.click("Written in Here");
    window.has_written("What I said from there");
    window.gone("Written in Here");
    window.click("There");
    window.see("Written in Here");
    listener.says("All that I said");
    window.press("Finish dictation");
    window.gone("Written in Here");
    assert!(!window.records());
    assert_eq!(window.text(), "");
    window.click("Here");
    window.has_written("All that I said");
}

#[test]
fn what_is_said_shows_before_what_waits_on_another_machine() {
    if !hears("spoken::what_is_said_shows_before_what_waits_on_another_machine", Some(speech(40))) {
        return;
    }
    let Some((core, other, listener)) = attic("both-said") else { return };
    other.rests(other.conversation("There", "Hello from there"));
    Listener::ready(&other).says("What I said there");
    listener.says("What I said");
    let mut window = core.window();
    window.see("There");
    window.click("Here");
    window.see("Retry this answer");
    window.dictate();
    window.click("There");
    window.see("Written in Here");
    listener.fails();
    window.press("Finish dictation");
    window.see("Retry transcription");
    window.dictate();
    window.click("Here");
    window.see("Written in There");
    window.gone("Retry transcription");
    window.press("Finish dictation");
    window.gone("Written in There");
    listener.says("All that I said");
    window.press("Retry transcription");
    window.has_written("All that I said");
    window.click("There");
    window.has_written("What I said there");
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
