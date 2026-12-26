//! What keeps a conversation from running, and the ways out of it in the box.

use super::Core;
use api::providers::{SetEnabled, SetEnabledParams};
use egui_kittest::kittest::Queryable;

const TURN_ON: &str =
    "Turn on: Echo is turned off. Turn it on, or pick another model, to continue this conversation.";

#[test]
fn an_agent_that_is_off_is_turned_on_from_the_box() {
    let Some(core) = Core::paced("held", 0) else { return };
    let thread = core.conversation("Held back", "First words");
    core.rests(thread);
    let mut window = core.window();
    window.click("Held back");
    window.see("First words");
    assert!(window.harness.query_by_label(TURN_ON).is_none());
    let off = SetEnabledParams { provider_id: "echo".into(), enabled: false };
    core.runtime.block_on(core.client.call::<SetEnabled>(&off)).unwrap();
    window.click(TURN_ON);
    window.gone(TURN_ON);
    window.ask("Second words");
}
