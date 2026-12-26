//! What a person says is written, whatever happens around the box meanwhile.

use super::{
    Core, Window,
    early::slow,
    voice::{Listener, hears, speech},
};
use api::projects;
use egui::{Key, Modifiers, RawInput, ViewportId, accesskit::Role};
use egui_kittest::kittest::Queryable;
use std::fs;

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

    /// Begins, and says something.
    fn dictate(&mut self) {
        self.click("Dictate");
        self.see("Live preview");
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
