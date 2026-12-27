//! A page that the system draws in a window: it opens, goes where it may, says what it is called, and lets go of the
//! keyboard. The system lets only the first thread of a program have one. On Linux it wants a screen, and the program of
//! `crates/page` beside it: `cargo build -p boite-page --features webkit`.

#[cfg(target_os = "linux")]
#[path = "page/beside.rs"]
mod beside;
#[path = "page/steps.rs"]
mod steps;
#[path = "page/tried.rs"]
mod tried;

fn main() {
    if app::web::draws() {
        #[cfg(target_os = "linux")]
        if beside::is_one() {
            return tried::run();
        }
        tried::run();
        #[cfg(target_os = "linux")]
        beside::goes_with_its_window();
    } else {
        println!("test result: ok. nothing draws pages here: boite-page or WebKitGTK is missing");
    }
}
