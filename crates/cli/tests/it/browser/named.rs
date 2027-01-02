//! Opening an address in the tab that is named, which is not always the current one.

use super::{Typed, pages::serve, panel::Panel, start};
use crate::core::Folder;
use api::settings;
use serde_json::{Value, json};

impl Typed<'_> {
    /// The tabs of the conversation: the name of each and its address.
    async fn tabs(&self) -> Vec<(String, String)> {
        let status: Value = serde_json::from_str(&self.say(&["status", "--json"]).await).unwrap();
        let text = |value: &Value| value.as_str().unwrap().to_string();
        status["value"]["tabs"].as_array().unwrap().iter().map(|tab| (text(&tab["tabId"]), text(&tab["url"]))).collect()
    }

    /// A tab of its own on this page, which is the current one from then on.
    async fn another(&self, words: &[&str]) -> String {
        self.say(&[&["tab", "new", "-q"], words].concat()).await;
        self.tabs().await.pop().unwrap().0
    }

    async fn addresses(&self) -> Vec<String> {
        self.tabs().await.into_iter().map(|(_, url)| url).collect()
    }
}

#[tokio::test]
async fn an_address_opens_in_the_tab_it_is_typed_with() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let other = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let site = serve();
    let [form, second, around, live] = ["form", "second", "around", "live"].map(|page| format!("{site}/{page}"));
    let first = typed.another(&[&form]).await;
    let last = typed.another(&[&second]).await;
    let foreign = other.another(&[&form]).await;

    typed.say(&["open", "-q", "--tab", &first, &around]).await;
    assert_eq!(typed.addresses().await, [&*around, &*second]);
    // Named by the last word alone. What is shown of the page is what was opened.
    typed.say(&["tab", &last]).await;
    let shown = typed.say(&["open", &form, &first]).await;
    assert!(shown.contains("Sign up") && !shown.contains("a new window"), "{shown}");
    assert_eq!(typed.addresses().await, [&*form, &*second]);

    typed.say(&["tab", &last]).await;
    for (words, why) in [
        (vec!["open", &around, "--tab", "browser:nowhere"], "no browser tab browser:nowhere in this conversation"),
        (vec!["open", &around, "--tab", &foreign], "in this conversation; browser status lists them"),
        (vec!["tab", "new", &around, "--tab", &first], "a new browser tab has no name yet"),
    ] {
        let refused = typed.run(&words, "").await.unwrap_err();
        assert!(refused.contains(why), "{words:?}: {refused}");
    }
    assert_eq!(typed.addresses().await, [&*form, &*second]);
    assert_eq!(other.addresses().await, [&*form]);

    // Without a name it is the current one, as ever.
    typed.say(&["open", "-q", &live]).await;
    assert_eq!(typed.addresses().await, [&*form, &*live]);

    // One that a person uses stays where it is, though it is not the current one.
    let mut panel = Panel::open(&core, typed.thread, 640).await;
    typed.say(&["tab", &first]).await;
    panel.input(json!({ "kind": "tap", "x": 0.2, "y": 0.5 })).await;
    panel.until(|page| page.title == "Clicked").await;
    let refused = typed.run(&["open", &around, "--tab", &last], "").await.unwrap_err();
    assert!(refused.contains(&format!("the user is using browser tab {last}")), "{refused}");
    assert_eq!(typed.addresses().await, [&*form, &*live]);
    core.stop().await;
}

#[tokio::test]
async fn a_script_opens_its_pages_in_the_tab_it_is_aimed_at() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let site = serve();
    let [form, second, around, live] = ["form", "second", "around", "live"].map(|page| format!("{site}/{page}"));
    let (one, two) = (typed.another(&[&form]).await, typed.another(&[&around]).await);
    let last = typed.another(&[&second]).await;

    let opens = "await page.open(args[0]); return page.get('title')";
    let ran = typed.run(&["run", "-", "--tab", &one, &live], opens).await.unwrap();
    assert_eq!(ran.lines().last(), Some("Live"), "{ran}");
    assert_eq!(typed.addresses().await, [&*live, &*around, &*second]);

    // Two at once, each with its own, neither of them the current one. They read before they open, and after.
    typed.say(&["tab", &last]).await;
    let both = "
      const [address, own, other] = args, titles = [];
      const met = async mark => {
        await page.eval(`localStorage['${own}${mark}'] = 1`);
        while (!await page.eval(`localStorage['${other}${mark}'] ?? 0`)) await sleep(20);
      };
      await met(1);
      titles.push(await page.get('title'));
      await page.open(address);
      await met(2);
      titles.push(await page.get('title'));
      return titles.join();
    ";
    let [first, next] = [["run", "-", "--tab", &one, &form, "a", "b"], ["run", "-", "--tab", &two, &live, "b", "a"]];
    let (first, next) = tokio::join!(typed.run(&first, both), typed.run(&next, both));
    for (ran, titles) in [(first, "Live,Form"), (next, "Around,Live")] {
        let ran = ran.unwrap();
        assert_eq!(ran.lines().last(), Some(titles), "{ran}");
    }
    assert_eq!(typed.addresses().await, [&*form, &*live, &*second]);

    // The same when opening is the first thing that each does.
    typed.say(&["tab", &last]).await;
    let [first, next] = [["run", "-", "--tab", &one, &around], ["run", "-", "--tab", &two, &form]];
    let (first, next) = tokio::join!(typed.run(&first, opens), typed.run(&next, opens));
    for (ran, title) in [(first, "Around"), (next, "Form")] {
        let ran = ran.unwrap();
        assert_eq!(ran.lines().last(), Some(title), "{ran}");
    }
    assert_eq!(typed.addresses().await, [&*around, &*form, &*second]);

    typed.say(&["tab", &last]).await;
    let private = "await page.open(args[0], { profile: 'private' })";
    for script in [opens, private] {
        let refused = typed.run(&["run", "-", "--tab", "browser:nowhere", &live], script).await.unwrap_err();
        assert!(refused.contains("no browser tab browser:nowhere in this conversation"), "{script}: {refused}");
    }
    assert_eq!(typed.addresses().await, [&*around, &*form, &*second]);

    // A step that names another tab is the only one there.
    let once = "
      await page.command('open', args[0], '--tab', args[1]);
      const title = await page.get('title');
      await page.open(args[2]);
      return [title, await page.get('title')].join();
    ";
    let ran = typed.run(&["run", "-", "--tab", &one, &live, &two, &second], once).await.unwrap();
    assert_eq!(ran.lines().last(), Some("Around,Second"), "{ran}");
    assert_eq!(typed.addresses().await, [&*second, &*live, &*second]);
    for (tab, page) in [(&one, &around), (&two, &form), (&last, &second)] {
        typed.say(&["open", "-q", "--tab", tab, page]).await;
    }

    // One that asks for a new tab has it, and goes on there.
    let news = "
      await page.open(args[0], { profile: 'private' });
      const titles = [await page.get('title')];
      await page.command('tab', 'new', args[1]);
      return [...titles, await page.get('title')].join();
    ";
    let ran = typed.run(&["run", "-", "--tab", &one, &live, &second], news).await.unwrap();
    assert_eq!(ran.lines().last(), Some("Live,Second"), "{ran}");
    assert_eq!(typed.addresses().await, [&*around, &*form, &*second, &*live, &*second]);
    core.stop().await;
}

/// It began in none: where it opens a page is for the core to say, as another script may be in the tab it went to.
#[tokio::test]
async fn a_script_that_only_goes_to_a_tab_leaves_it_to_another() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    let site = serve();
    let [form, second, around, live] = ["form", "second", "around", "live"].map(|page| format!("{site}/{page}"));
    let first = typed.another(&[&form]).await;
    typed.another(&[&second]).await;
    let script = "
      const [tab, address, own, other] = args;
      const met = async mark => {
        await page.eval(`localStorage['${own}${mark}'] = 1`);
        while (!await page.eval(`localStorage['${other}${mark}'] ?? 0`)) await sleep(20);
      };
      await page.tab(tab);
      await met(1);
      await page.open(address);
      await met(2);
      return page.get('title');
    ";
    let [one, two] = [["run", "-", &first, &around, "a", "b"], ["run", "-", &first, &live, "b", "a"]];
    let (one, two) = tokio::join!(typed.run(&one, script), typed.run(&two, script));
    for (ran, title) in [(one, "Around"), (two, "Live")] {
        let ran = ran.unwrap();
        assert_eq!(ran.lines().last(), Some(title), "{ran}");
    }

    let closes = "
      await page.tab(args[0]);
      await page.command('close');
      await page.open(args[1]);
      return page.get('title');
    ";
    let ran = typed.run(&["run", "-", &first, &form], closes).await.unwrap();
    assert_eq!(ran.lines().last(), Some("Form"), "{ran}");
    core.stop().await;
}

/// Or a page meant for one account opens with the sign-ins of another.
#[tokio::test]
async fn a_named_tab_keeps_its_profile() {
    let folder = Folder::new();
    let Some(core) = start(&folder).await else { return };
    let typed = Typed { folder: &folder, thread: core.thread(&folder).await.id };
    core.ask::<settings::Set>(json!({ "browserProfiles": [{ "id": "p-work", "name": "Work" }] })).await;
    let site = serve();
    let [form, second, around] = ["form", "second", "around"].map(|page| format!("{site}/{page}"));
    let mut tabs = vec![];
    for (profile, who) in [("default", "Ada"), ("Work", "Grace")] {
        tabs.push(typed.another(&[&form, "--profile", profile]).await);
        typed.say(&["eval", &format!("document.cookie = 'who={who}'")]).await;
    }
    let [own, work] = &tabs[..] else { unreachable!() };
    let cookie = "await page.open(args[0]); return page.eval('document.cookie')";

    typed.say(&["open", "-q", &second, "--tab", own]).await;
    assert_eq!(typed.say(&["eval", "--tab", own, "document.cookie"]).await, "who=Ada");
    assert_eq!(typed.addresses().await, [&*second, &*form]);
    typed.say(&["tab", work]).await;
    let ran = typed.run(&["run", "-", "--tab", own, &around], cookie).await.unwrap();
    assert_eq!(ran.lines().last(), Some("who=Ada"), "{ran}");
    assert_eq!(typed.addresses().await, [&*around, &*form]);

    // Both are named: they agree, or nothing is opened.
    typed.say(&["tab", work]).await;
    typed.say(&["open", "-q", &second, "--tab", own, "--profile", "Default"]).await;
    assert_eq!(typed.addresses().await, [&*second, &*form]);
    typed.say(&["tab", work]).await;
    let refused = typed.run(&["open", &around, "--tab", own, "--profile", "work"], "").await.unwrap_err();
    assert!(refused.contains(&format!("browser tab {own} is in profile Default, not Work")), "{refused}");
    let unknown = typed.run(&["open", &around, "--tab", own, "--profile", "Nobody"], "").await.unwrap_err();
    assert!(unknown.contains("no browser profile is named Nobody"), "{unknown}");
    assert_eq!(typed.addresses().await, [&*second, &*form]);
    core.stop().await;
}
