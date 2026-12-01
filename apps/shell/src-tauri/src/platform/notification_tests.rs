#[test]
fn desktop_notifications_do_not_use_applescript() {
    // macOS attributes AppleScript notifications to Script Editor. Startup
    // dialogs can still use `display alert` without affecting notifications.
    assert!(
        !include_str!("posix.rs").contains("display notification"),
        "AppleScript posts notifications as Script Editor instead of Boite"
    );
}
