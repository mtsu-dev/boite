//! Pages of the web for the native window, drawn by the WebKitGTK of the computer where nobody sees them. The window
//! starts it with its first page, and it ends with the last one, or with the window however that ends.

mod around;
mod asks;
mod copies;
mod hands;
mod picture;
mod view;

use gtk::glib::MainContext;
use page::{Ask, Said};
use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    fs::File,
    io::{self, BufRead, Write},
    os::fd::AsFd,
    process,
    sync::OnceLock,
    thread,
};
use view::View;

thread_local! {
    static VIEWS: RefCell<HashMap<u32, View>> = RefCell::default();
}

/// The way to the window.
static WINDOW: OnceLock<File> = OnceLock::new();

/// Keeps that way for this program. WebKit starts others, which would have it too, and one that hangs stays after us:
/// the window would wait for it, and never hear that we ended.
fn keep() -> io::Result<File> {
    let window = io::stdout().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdout(File::options().write(true).open("/dev/null")?)?;
    Ok(window.into())
}

fn main() {
    let keys = env::args().nth(1).unwrap_or_default();
    let is_kept = keep().is_ok_and(|window| WINDOW.set(window).is_ok());
    if !is_kept || gtk::init().is_err() {
        process::exit(1);
    }
    view::settle();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(asked) = line.map_err(drop).and_then(|line| serde_json::from_str(&line).map_err(drop)) else {
                break;
            };
            let keys = keys.clone();
            MainContext::default().invoke(move || hear(asked, &keys));
        }
        // The window is gone, or has no page left.
        process::exit(0);
    });
    gtk::main();
}

fn hear((page, ask): (u32, Ask), keys: &str) {
    match ask {
        Ask::Open(source, jar) => match View::open(page, &source, &jar, keys) {
            Some(view) => drop(VIEWS.with_borrow_mut(|views| views.insert(page, view))),
            None => say(page, &Said::Broke),
        },
        Ask::Close => drop(VIEWS.with_borrow_mut(|views| views.remove(&page))),
        ask => {
            // What it does may call us back: nothing is held meanwhile.
            let view = VIEWS.with_borrow(|views| views.get(&page).cloned());
            if let Some(view) = view {
                view.does(ask);
            }
        }
    }
}

/// Says this to the window. Without one there is nobody to draw for.
fn say(page: u32, said: &Said) {
    let mut line = serde_json::to_vec(&(page, said)).unwrap_or_default();
    line.push(b'\n');
    if WINDOW.get().is_none_or(|mut window| window.write_all(&line).is_err()) {
        process::exit(0);
    }
}
