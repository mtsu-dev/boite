//! What is left of each account, over the icon beside the clock. A test has one window, so it opens in that one.

use super::{super::STUCK, Window, codex};
use api::accounts::{Add, AddParams, Quotas, QuotasParams};
use app::desk::Wish;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use serde_json::json;
use std::{fs, path::Path, time::Instant};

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
