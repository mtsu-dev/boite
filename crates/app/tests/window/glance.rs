//! What is left of each account, over the icon beside the clock. A test has one window, so it opens in that one.

use super::{super::STUCK, Core, Window, codex};
use api::{
    accounts::{Add, AddParams, Quotas, QuotasParams},
    gateway::Configure,
};
use app::App;
use app::desk::Wish;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    thread,
    time::Instant,
};

const ICON: [i32; 4] = [1000, 780, 1024, 800];
const AGAIN: &str = "Refresh quotas";

impl Window<'_> {
    fn icon(&mut self, icon: Option<[i32; 4]>) {
        self.harness.state_mut().wished(Wish::Hover(icon));
        self.harness.step();
    }
}

#[test]
fn it_opens_over_the_icon_and_the_arrows_give_the_accounts_another_order() {
    let Some(core) = codex("glance") else { return };
    // With no project there is no list, and its foot goes with it.
    core.quiet("site", 0);
    let add = AddParams {
        provider_id: "codex".into(),
        label: "Work".into(),
        use_default_location: false,
        antigravity_cli: None,
    };
    let work = core.runtime.block_on(core.client.call::<Add>(&add)).unwrap();
    let home = work.isolation_dir.as_deref().map(Path::new).unwrap();
    for file in ["auth.json", "limits.json"] {
        fs::copy(core.folder.join(".codex").join(file), home.join(file)).unwrap();
    }
    let start = Instant::now();
    let known = loop {
        let all = QuotasParams { refresh: true, request_id: None };
        let all = core.runtime.block_on(core.client.call::<Quotas>(&all)).unwrap();
        let read: Vec<_> = all.into_iter().filter(|one| !one.limits.windows.is_empty()).collect();
        if read.len() == 2 {
            break read;
        }
        assert!(start.elapsed() < STUCK, "{read:?}");
    };
    let first = known.iter().find(|one| one.account_id != work.id.to_string()).unwrap().account_id.clone();
    core.set(json!({ "quotaOrder": [first, work.id] }));

    let mut window = core.window();
    window.see("40% left");
    window.icon(Some(ICON));
    window.see(AGAIN);
    window.see("Work: 40% left");
    window.harness.get_by_role_and_label(Role::Button, "Work: 40% left").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.until("the new order", |_| json!(core.settings().quota_order) == json!([work.id, first]));
    // It goes with the pointer, and comes back with it.
    window.icon(None);
    window.gone(AGAIN);
    window.icon(Some(ICON));
    window.see(AGAIN);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone(AGAIN);
    window.icon(None);
    window.icon(Some(ICON));
    window.click("Limits page");
    window.see("Resume conversations after a usage limit");
    window.gone("Limits page");
}

/// The page reads them by itself when it opens. Each account shows as read once it answered, and not before.
#[test]
fn the_page_reads_the_limits_when_it_opens_and_shows_which_account_is_still_asked() {
    let Some(core) = codex("limits-read") else { return };
    core.quiet("site", 0);
    let add = serde_json::from_value(json!({ "providerId": "codex", "label": "Work" })).unwrap();
    let work = core.runtime.block_on(core.client.call::<Add>(&add)).unwrap();
    let home = work.isolation_dir.as_deref().map(Path::new).unwrap();
    fs::copy(core.folder.join(".codex/auth.json"), home.join("auth.json")).unwrap();
    let limits = json!({ "rateLimits": { "primary": { "usedPercent": 75, "windowDurationMins": 10080 } } });
    fs::write(home.join("limits.json"), limits.to_string()).unwrap();
    fs::write(home.join("hold"), "").unwrap();
    let is_busy = |window: &Harness<App>, role, name: &str| {
        window.query_all_by_role_and_label(role, name).any(|one| one.accesskit_node().data().is_busy())
    };
    let mut window = core.window();
    window.page("Limits");
    window.until("the reading", |window| is_busy(window, Role::Button, AGAIN));
    // The first account answered: its bar has its colour again while the other one is awaited.
    window.until("the first account", |window| {
        let bars = window.query_all_by_role_and_label(Role::ProgressIndicator, "Weekly: 40% left").count();
        bars == 1 && !is_busy(window, Role::ProgressIndicator, "Weekly: 40% left")
    });
    assert!(is_busy(&window.harness, Role::Button, AGAIN));
    fs::remove_file(home.join("hold")).unwrap();
    window.see("Weekly: 25% left");
    window.until("the end of the reading", |window| !is_busy(window, Role::Button, AGAIN));
}

/// What a gateway has is called as it says and looks as it says: the window knows none of its services.
#[test]
fn the_accounts_of_a_gateway_come_with_the_name_and_the_logo_it_gives_them() {
    let Some(core) = Core::start("limits-logo") else { return };
    core.quiet("site", 0);
    // `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M0 0h8v8H0z"/></svg>`
    let image = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCA4IDgiPjxwYXRoIGQ9Ik0wIDBoOHY4SDB6Ii8+PC9zdmc+";
    let window = json!({ "id": "month", "label": "Monthly", "used_percent": 25 });
    let entry = json!({ "id": "a", "label": "Shared key", "accounts": 1, "status": "ready", "windows": [window] });
    let pool = json!({ "provider": "k1", "name": "Studio keys", "logo": { "dark": image }, "entries": [entry] });
    let said = json!({ "providers": [pool] }).to_string();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut asked = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            asked.find(String::is_empty);
            let head = format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}", said.len());
            let _ = write!(stream, "{head}\r\n\r\n{said}");
        }
    });
    let proxy = json!({ "enabled": true, "kind": "douane", "baseUrl": url, "dashboardUrl": url });
    let params = serde_json::from_value(json!({ "subscriptionProxy": proxy })).unwrap();
    core.runtime.block_on(core.client.call::<Configure>(&params)).unwrap();

    let mut window = core.window();
    window.page("Limits");
    window.see("Studio keys");
    window.see("Monthly: 75% left");
    // Drawn at the size of each place, over the group and on its card.
    for side in [18, 22] {
        window.until("the logo", |window| {
            let textures = window.ctx.tex_manager();
            let is_it = |name: &str, size| name == "quota logo" && size == [side, side];
            textures.read().allocated().any(|(_, texture)| is_it(&texture.name, texture.resolution))
        });
    }
}

/// The list of many accounts has a height of its own, which a person changes by its upper edge and finds again.
#[test]
fn a_person_makes_the_limits_taller_and_finds_them_so_again() {
    let Some(core) = codex("limits-tall") else { return };
    core.conversation("Here", "Hello");
    for nth in 0..12 {
        let add = json!({ "providerId": "codex", "label": format!("Seat {nth}") });
        let seat = core.runtime.block_on(core.client.call::<Add>(&serde_json::from_value(add).unwrap())).unwrap();
        let home = seat.isolation_dir.as_deref().map(Path::new).unwrap();
        for file in ["auth.json", "limits.json"] {
            fs::copy(core.folder.join(".codex").join(file), home.join(file)).unwrap();
        }
    }
    let start = Instant::now();
    loop {
        let all = QuotasParams { refresh: true, request_id: None };
        let all = core.runtime.block_on(core.client.call::<Quotas>(&all)).unwrap();
        if all.iter().filter(|one| !one.limits.windows.is_empty()).count() > 12 {
            break;
        }
        assert!(start.elapsed() < STUCK, "{all:?}");
    }
    const EDGE: &str = "Resize the height. Double-click for the usual one.";
    let opened = |window: &mut Window| {
        window.click("Account limits");
        window.see("Seat 0");
        window.wait();
    };
    // From its upper edge to the foot of its button, where it ends too.
    let tall = |window: &Window| {
        let button = window.harness.get_by_role_and_label(Role::Button, "Account limits").rect();
        button.bottom() - window.harness.get_by_role_and_label(Role::Button, AGAIN).rect().top() + 5.0
    };
    let mut window = core.window();
    window.click("Here");
    opened(&mut window);
    // Beside the list, whose projects stay in view.
    let gear = window.harness.get_by_role_and_label(Role::Button, "Settings").rect();
    let edge = window.harness.get_by_role_and_label(Role::Splitter, EDGE).rect();
    assert!(edge.left() > gear.right(), "{edge} over the list, whose last button is at {gear}");
    let usual = tall(&window);
    assert!((440.0..=464.0).contains(&usual), "{usual}");
    let edge = window.harness.get_by_role_and_label(Role::Splitter, EDGE).rect().center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let to = edge - vec2(0.0, 150.0);
    let steps = [
        Event::PointerMoved(edge),
        button(edge, true),
        Event::PointerMoved(edge - vec2(0.0, 50.0)),
        Event::PointerMoved(to),
        button(to, false),
    ];
    for event in steps {
        window.harness.event(event);
        window.harness.step();
    }
    window.wait();
    let pulled = tall(&window);
    assert!((pulled - usual - 150.0).abs() < 4.0, "{usual} became {pulled}");
    // The keyboard does the same.
    window.harness.get_by_role_and_label(Role::Splitter, EDGE).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.wait();
    let less = tall(&window);
    assert!((pulled - less - 16.0).abs() < 2.0, "{pulled} became {less}");
    drop(window);
    // It opens on the conversation it was left on.
    let mut window = core.window();
    window.see("Hello");
    opened(&mut window);
    assert!((tall(&window) - less).abs() < 2.0, "{} after {less}", tall(&window));
    // They can be kept in sight from there, not only from their page.
    window.click("Pin model quotas");
    window.until("they are kept in sight", |_| core.kept()["pinned"] == true);
}
