//! The projects of the list, in the categories a person makes.

use super::{Core, Window};
use api::{
    Empty, ProjectId,
    group::Get as Grouped,
    projects::{self, AddCategory, Categories, SetCategory},
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use std::fs;

#[test]
fn a_person_puts_a_project_in_a_category() {
    let started = Core::among("categories", 15, |folder| {
        let kept = r#"{ "display": { "own_order": true }, "experiments": ["categories"] }"#;
        fs::create_dir(folder.join("data")).unwrap();
        fs::write(folder.join("data/window.json"), kept).unwrap();
        Vec::new()
    });
    let Some(core) = started else { return };
    core.conversation("Rewrite the parser", "The first words");
    let mut window = core.window();
    window.see("Rewrite the parser");
    window.hover("site");
    window.click("Actions of site");
    window.click("Category");
    window.click("New category");
    window.until("the field of its name", |window| window.query_by_role(Role::TextInput).is_some());
    window.fits(&["Create", "Cancel"]);
    window.harness.get_by_role(Role::TextInput).type_text("Work");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    // It takes the project, whose conversations leave the list while it is closed.
    window.click("Work");
    window.gone("Rewrite the parser");
    window.click("Work");
    window.see("Rewrite the parser");
    let kept = core.runtime.block_on(core.client.call::<projects::List>(&Empty {})).unwrap();
    assert!(kept[0].category.is_some());
}

/// These buttons, from the top of the list.
fn sorts(window: &mut Window, names: &[&str]) {
    window.until(&format!("the order {names:?}"), |window| {
        let top = |name: &&str| Some(window.query_by_role_and_label(Role::Button, name)?.rect().top());
        let tops: Option<Vec<_>> = names.iter().map(top).collect();
        tops.is_some_and(|tops| tops.is_sorted_by(|one, next| one < next))
    });
}

/// The machine that led in the app before this window is another one, and has a category that this computer does not.
#[test]
fn the_categories_of_two_machines_are_as_the_person_left_them() {
    let Some(core) = Core::paced("groups", 0) else { return };
    let Some(other) = Core::paced("groups-other", 0) else { return };
    core.joins(&other);
    core.quiet("Garden", 1);
    other.quiet("Cellar", 1);
    let add = |core: &Core, name: &str| core.call::<AddCategory>(json!({ "name": name })).id;
    let puts = |core: &Core, category: &str| {
        let project = core.call::<projects::List>(json!({}))[0].id;
        core.call::<SetCategory>(json!({ "projectId": project, "categoryId": category }));
    };
    add(&core, "Work");
    puts(&core, &add(&core, "Play"));
    let errands = add(&other, "Errands");
    puts(&other, &errands);
    add(&other, "Work");
    core.calls(&other, "Attic");
    let path = core.folder.join("data/window.json");
    let mut kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let id = other.call::<Grouped>(json!({})).unwrap().own;
    kept["machine_order"] = json!([{ "core": id }, {}]);
    kept["experiments"] = json!(["categories"]);
    kept["display"] = json!({ "own_order": true });
    // As a window before this one wrote it.
    kept["shut"] = json!([errands]);
    fs::write(&path, kept.to_string()).unwrap();

    let mut window = core.window();
    sorts(&mut window, &["Errands", "Work", "Play"]);
    window.see("Garden");
    assert!(window.harness.query_by_label("Cellar").is_none(), "it was folded, on whatever machine it is");

    // One that only this computer has goes before those that only the other one has.
    for _ in 0..2 {
        window.hover("Play");
        window.click("Actions of the category Play");
        window.click("Move category up");
        window.wait();
    }
    sorts(&mut window, &["Play", "Errands", "Work"]);
    window.until("both machines", |_| {
        let names =
            |core: &Core| core.call::<Categories>(json!({})).into_iter().map(|one| one.name).collect::<Vec<_>>();
        names(&core) == ["Play", "Work"] && names(&other) == ["Errands", "Work"]
    });
    window.click("Errands");
    window.see("Cellar");
    drop(window);
    let mut window = core.window();
    sorts(&mut window, &["Play", "Errands", "Work"]);
    window.see("Cellar");
}

/// Two machines whose list is in the order of the person, with these projects in these categories. An empty name is none.
fn grouped(name: &str, here: &[(&str, &str)], there: &[(&str, &str)]) -> Option<(Core, Core)> {
    let (core, other) = (Core::paced(name, 0)?, Core::paced(name, 0)?);
    core.joins(&other);
    for (core, projects) in [(&core, here), (&other, there)] {
        for (project, category) in projects {
            core.quiet(project, 1);
            if !category.is_empty() {
                let category = core.call::<AddCategory>(json!({ "name": category })).id;
                let project = core.project(project).id;
                core.call::<SetCategory>(json!({ "projectId": project, "categoryId": category }));
            }
        }
    }
    core.calls(&other, "Attic");
    let order: Vec<ProjectId> = here.iter().map(|(name, _)| core.project(name).id).collect();
    let path = core.folder.join("data/window.json");
    let mut kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    kept["experiments"] = json!(["categories"]);
    kept["display"] = json!({ "own_order": true });
    kept["order"] = json!(order);
    fs::write(&path, kept.to_string()).unwrap();
    Some((core, other))
}

impl Core {
    fn categories(&self) -> Vec<String> {
        self.call::<Categories>(json!({})).into_iter().map(|one| one.name).collect()
    }

    /// The category that a project of it is in.
    fn sorted(&self, project: &str) -> Option<String> {
        let own = self.project(project).category?;
        self.call::<Categories>(json!({})).into_iter().find(|one| one.id == own).map(|one| one.name)
    }
}

impl Window<'_> {
    /// Takes something by the button there, and has the pointer go to all of these places without letting go.
    fn holds_over(&mut self, from: Pos2, way: &[Pos2]) {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        let press = Event::PointerButton { pos: from, button, pressed: true, modifiers };
        for event in [Event::PointerMoved(from), press, Event::PointerMoved(from + vec2(0.0, 12.0))] {
            self.harness.event(event);
            self.harness.step();
        }
        for at in way {
            self.harness.event(Event::PointerMoved(*at));
            self.harness.run_steps(4);
        }
    }

    fn lets_go(&mut self, pos: Pos2) {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        self.harness.event(Event::PointerButton { pos, button, pressed: false, modifiers });
        self.harness.step();
    }
}

/// It was made on the machine in front, which does not know the project of another one.
#[test]
fn a_new_category_is_made_on_the_machine_of_its_project() {
    let Some((core, other)) = grouped("made", &[("Garden", "Work")], &[("Cellar", "")]) else { return };
    let mut window = core.window();
    window.see("Cellar 0");
    // The list slides to its place first.
    window.wait();
    window.hover("Cellar");
    window.click("Actions of Cellar");
    window.click("Category");
    window.click("New category");
    window.until("the question", |window| window.query_by_role(Role::TextInput).is_some());
    // Without a name there is nothing to make, and the question stays.
    window.key(Modifiers::NONE, Key::Enter);
    window.harness.run_steps(2);
    window.harness.get_by_role(Role::TextInput).type_text("Été à deux");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.holds("the new category", || other.sorted("Cellar").as_deref() == Some("Été à deux"));
    assert_eq!(core.categories(), ["Work"]);
    window.see("Été à deux");
    // And to its new order.
    window.wait();
    // One that this machine lacks has the name that another one gave it.
    window.hover("Cellar");
    window.click("Actions of Cellar");
    window.click("Category");
    window.click("New category");
    window.until("the question", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.get_by_role(Role::TextInput).type_text("work");
    window.harness.step();
    window.click("Create");
    window.holds("it with the other one", || other.sorted("Cellar").as_deref() == Some("work"));
    sorts(&mut window, &["Work", "Garden", "Cellar"]);
}

#[test]
fn a_category_takes_another_name_on_every_machine() {
    let here = [("Garden", "Work"), ("Kitchen", "Play")];
    let Some((core, other)) = grouped("renamed", &here, &[("Cellar", "Work")]) else { return };
    let mut window = core.window();
    window.see("Cellar 0");
    window.click("Work");
    window.gone("Cellar 0");
    let asks = |window: &mut Window| {
        window.hover("Work");
        window.click("Actions of the category Work");
        window.click("Rename category");
        window.until("the question", |window| {
            window.query_by_role(Role::TextInput).is_some_and(|field| field.is_focused())
        });
    };
    // Escape gives up what was written, which went nowhere else.
    asks(&mut window);
    window.harness.event(Event::Text("Nothing".into()));
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::Escape);
    window.until("the end of the question", |window| window.query_by_role(Role::TextInput).is_none());
    let written = window.harness.query_by_role(Role::MultilineTextInput).and_then(|written| written.value());
    assert!(written.is_none_or(|written| written.is_empty()));
    assert_eq!(core.categories(), ["Work", "Play"]);
    // Its whole name is chosen: what is typed takes its place, while the list hears of something else.
    asks(&mut window);
    core.quiet("Shed", 1);
    window.see("Shed 0");
    window.harness.event(Event::Text("Atelier".into()));
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::Enter);
    window.holds("the name", || core.categories() == ["Atelier", "Play"] && other.categories() == ["Atelier"]);
    sorts(&mut window, &["Atelier", "Play", "Kitchen"]);
    window.wait();
    assert!(window.harness.query_by_label("Cellar 0").is_none(), "it stays folded");
    assert_eq!(core.sorted("Garden").as_deref(), Some("Atelier"));
    // The name of another one is refused: this one keeps its own, and stays folded.
    window.hover("Atelier");
    window.click("Actions of the category Atelier");
    window.click("Rename category");
    window.harness.run_steps(2);
    window.harness.event(Event::Text("Play".into()));
    window.harness.step();
    window.click("Save");
    window.wait();
    assert_eq!(
        (core.categories(), other.categories()),
        (vec!["Atelier".into(), "Play".into()], vec!["Atelier".into()])
    );
    assert!(window.harness.query_by_label("Cellar 0").is_none());
}

/// Its new name comes back once from each machine that has it, and the one that is off says nothing.
#[test]
fn a_folded_category_stays_so_under_its_new_name_while_a_machine_is_off() {
    let Some((core, other)) = grouped("renamed-away", &[("Garden", "Work")], &[("Cellar", "Work")]) else { return };
    let mut window = core.window();
    window.see("Cellar 0");
    window.click("Work");
    window.gone("Garden 0");
    drop(other);
    window.hover("Work");
    window.click("Actions of the category Work");
    window.click("Rename category");
    window
        .until("the question", |window| window.query_by_role(Role::TextInput).is_some_and(|field| field.is_focused()));
    window.harness.event(Event::Text("Yard".into()));
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::Enter);
    window.holds("the name", || core.categories() == ["Yard"]);
    window.see("Yard");
    window.wait();
    assert!(window.harness.query_by_label("Garden 0").is_none(), "it stays folded");
    // What a person opens then stays open.
    window.click("Yard");
    window.see("Garden 0");
    window.wait();
    window.see("Garden 0");
}

#[test]
fn a_project_is_dragged_from_a_category_to_another() {
    let here = [("Garden", "Work"), ("Kitchen", "Play"), ("Pantry", "Play")];
    let Some((core, _other)) = grouped("dragged", &here, &[("Cellar", "Rest")]) else { return };
    let mut window = core.window();
    for name in ["Garden 0", "Pantry 0", "Cellar 0"] {
        window.see(name);
    }
    window.wait();
    let top = |window: &Window, name: &str| window.middle(name).y;
    // It stands before the other one in the order of all projects already, but in another category.
    let (from, to) = (window.middle("Garden"), window.middle("Kitchen"));
    let (was, next) = (top(&window, "Kitchen"), top(&window, "Pantry"));
    window.holds_over(from, &[to]);
    let made = top(&window, "Kitchen") - was;
    assert!(made > 40.0 && (made - (top(&window, "Pantry") - next)).abs() < 1.0, "the others make room: {made}");
    // Escape puts it back, and the others close up.
    window.key(Modifiers::NONE, Key::Escape);
    window.lets_go(to);
    window.wait();
    assert_eq!((top(&window, "Kitchen"), window.middle("Garden")), (was, from));
    assert_eq!(core.sorted("Garden").as_deref(), Some("Work"));
    // Let go there, it stays there.
    window.holds_over(from, &[to]);
    window.lets_go(to);
    window.holds("it in the other category", || core.sorted("Garden").as_deref() == Some("Play"));
    sorts(&mut window, &["Work", "Play", "Garden", "Kitchen", "Pantry"]);
    window.lies_still();
    // The last place of a category.
    let (from, to) = (window.middle("Garden"), window.middle("Pantry 0"));
    window.holds_over(from, &[to]);
    window.lets_go(to);
    sorts(&mut window, &["Play", "Kitchen", "Pantry", "Garden"]);
    // An empty one takes it under its name, a folded one opens under it.
    window.wait();
    let under = window.middle("Work") + vec2(0.0, 40.0);
    window.holds_over(window.middle("Garden"), &[under]);
    window.lets_go(under);
    window.holds("it in the empty one", || core.sorted("Garden").as_deref() == Some("Work"));
    window.click("Play");
    window.gone("Kitchen 0");
    window.wait();
    let (from, head) = (window.middle("Garden"), window.middle("Play"));
    window.holds_over(from, &[head, head + vec2(1.0, 0.0), head]);
    window.see("Kitchen 0");
    window.wait();
    let to = window.middle("Kitchen");
    window.harness.event(Event::PointerMoved(to));
    window.harness.run_steps(4);
    window.lets_go(to);
    window.holds("it in the one that opened", || core.sorted("Garden").as_deref() == Some("Play"));
    sorts(&mut window, &["Play", "Garden", "Kitchen", "Pantry"]);
    // The order outlives the window.
    drop(window);
    let mut window = core.window();
    sorts(&mut window, &["Work", "Play", "Garden", "Kitchen", "Pantry"]);
}

#[test]
fn a_category_is_dragged_among_the_others_on_every_machine() {
    let here = [("Garden", "Work"), ("Kitchen", "Play")];
    let Some((core, other)) = grouped("among", &here, &[("Cellar", "Play"), ("Den", "Work")]) else { return };
    let mut window = core.window();
    window.see("Den 0");
    window.wait();
    sorts(&mut window, &["Work", "Garden", "Play", "Kitchen"]);
    let (from, to) = (window.middle("Play"), window.middle("Work"));
    window.holds_over(from, &[to]);
    window.lets_go(to);
    sorts(&mut window, &["Play", "Kitchen", "Work", "Garden"]);
    window.holds("the order", || core.categories() == ["Play", "Work"]);
    assert_eq!(other.categories(), ["Play", "Work"]);
    // A press without a way folds it, and drags nothing.
    window.click("Play");
    window.gone("Kitchen 0");
    sorts(&mut window, &["Play", "Work", "Garden"]);
}
