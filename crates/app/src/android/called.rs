//! What a thing is called for a reader of the screen: its name with what it does, or what it is for, said once.

use egui::accesskit::{Live, Node, Role};

pub const fn is_field(role: Role) -> bool {
    matches!(role, Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput)
}

/// The name of a thing, with what it does. What is written in a text is its value. The one that is held is the one that
/// the person is on.
pub fn names(node: &mut Node, is_held: bool) {
    if is_field(node.role()) && node.value().is_some_and(|value| !value.is_empty()) {
        // What it is called would be read in the place of what is in it.
        return node.clear_label();
    }
    if node.role() == Role::Slider
        && let Some(at) = node.value().filter(|at| !at.is_empty()).map(str::to_owned)
    {
        // Where it stands is said with its name, and again as the person moves it.
        let name = node.label().unwrap_or_default();
        let both = match name {
            "" => at,
            _ if name.contains(&at) => name.to_owned(),
            _ => format!("{name}, {at}"),
        };
        node.set_label(both);
        node.clear_value();
        if is_held {
            node.set_live(Live::Polite);
        }
    }
    let is_text = node.role() == Role::Label;
    let name = if is_text { node.value() } else { node.label() }.filter(|name| !name.is_empty());
    let about = node.description().filter(|about| !name.is_some_and(|name| name.contains(about)));
    if let Some(about) = about.map(str::to_owned) {
        // A tip often begins with the name it is under, or ends with it.
        let name = name.filter(|name| !about.strip_suffix(name).is_some_and(|rest| rest.ends_with(' ')));
        let more = |name: &str| {
            let rest = about.strip_prefix(name);
            rest.and_then(|rest| rest.strip_prefix('\n').or(rest.strip_prefix(". "))).unwrap_or(&about).to_owned()
        };
        let both = name.map_or_else(|| about.clone(), |name| format!("{name}, {}", more(name)));
        if is_text { node.set_value(both) } else { node.set_label(both) }
    } else if name.is_none()
        && node.value().is_none_or(str::is_empty)
        && let Some(hint) = node.placeholder().map(str::to_owned)
    {
        node.set_label(hint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_is_named_once_with_what_it_does() {
        let named = |role, name: &str, about: &str| {
            let mut node = Node::new(role);
            if role == Role::Label {
                node.set_value(name)
            } else {
                node.set_label(name)
            }
            node.set_description(about);
            names(&mut node, false);
            let said = if role == Role::Label { node.value() } else { node.label() };
            said.unwrap_or_default().to_string()
        };
        assert_eq!(named(Role::Button, "Send", "Send"), "Send");
        assert_eq!(named(Role::Button, "Send", "Enter does it"), "Send, Enter does it");
        assert_eq!(named(Role::Button, "Copy the path", "the path"), "Copy the path");
        assert_eq!(named(Role::Button, "site", "site\n/work/site"), "site, /work/site");
        assert_eq!(named(Role::Button, "High", "High. It thinks longer"), "High, It thinks longer");
        assert_eq!(named(Role::Button, "Files", "Open Files"), "Open Files");
        assert_eq!(named(Role::Button, "", "Send"), "Send");
        assert_eq!(named(Role::Label, "3 h", "Since noon"), "3 h, Since noon");

        let mut field = Node::new(Role::TextInput);
        field.set_label("Name");
        field.set_description("How others see it");
        let mut written = field.clone();
        names(&mut field, true);
        assert_eq!(field.label(), Some("Name, How others see it"));
        written.set_value("Ada");
        names(&mut written, true);
        assert_eq!((written.label(), written.value()), (None, Some("Ada")), "its name hides what is in it");

        let mut slider = Node::new(Role::Slider);
        slider.set_label("Turns");
        slider.set_value("Monday: 3");
        let mut held = slider.clone();
        names(&mut slider, false);
        assert_eq!((slider.label(), slider.live()), (Some("Turns, Monday: 3"), None), "it speaks by itself");
        names(&mut held, true);
        assert_eq!((held.label(), held.live()), (Some("Turns, Monday: 3"), Some(Live::Polite)));
    }
}
