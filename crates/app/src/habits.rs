//! How a person starts work in this window: where it opens, what a panel with nothing in it opens on, and which of the
//! buttons show. The answer to "which one are you?" writes all of it at once, and each part changes by itself after.

use crate::{app::Order, panel::Surface};
use api::projects::Project;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Profile {
    Everyday,
    Developer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Start {
    Drafts,
    #[default]
    Project,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    #[default]
    Launcher,
    Files,
    Changes,
}

/// A button that can be put away. What it opens stays in the menus, the search and the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    Terminal,
    Branch,
    Context,
    Worktree,
    Limits,
    AddProject,
    Agents,
    Messages,
    Browser,
    Changes,
    Files,
    Tasks,
    Trace,
    Council,
    Incidents,
    Design,
}

/// Those that are put away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Value>")]
pub struct Hidden(pub Vec<Control>);

impl Hidden {
    /// Puts a button away, or brings it back.
    pub fn turned(&self, one: Control) -> Order {
        let mut hidden = self.0.clone();
        if hidden.contains(&one) {
            hidden.retain(|other| *other != one)
        } else {
            hidden.push(one)
        }
        Self(hidden).set()
    }

    pub fn set(self) -> Order {
        Order::Set("window.habits.hidden", serde_json::to_value(self).unwrap_or_default())
    }
}

impl From<Vec<Value>> for Hidden {
    /// One that this build does not have is not hidden.
    fn from(kept: Vec<Value>) -> Self {
        Self(kept.into_iter().filter_map(|name| serde_json::from_value(name).ok()).collect())
    }
}

/// Before anybody says otherwise, the window is as it was before it asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    /// Whether it is known if this is the first time here.
    pub settled: bool,
    /// The last answer, for the tour to show it.
    pub profile: Option<Profile>,
    pub start: Start,
    pub panel: Side,
    pub hidden: Hidden,
}

impl Profile {
    /// What a person who writes no code has no use for.
    pub fn hidden(self) -> Hidden {
        Hidden(match self {
            Self::Everyday => vec![Control::Terminal, Control::Trace],
            Self::Developer => Vec::new(),
        })
    }

    /// The one that puts away exactly these.
    pub fn of(hidden: &Hidden) -> Option<Self> {
        let same = |one: &Self| {
            let own = one.hidden().0;
            own.len() == hidden.0.len() && own.iter().all(|control| hidden.0.contains(control))
        };
        [Self::Everyday, Self::Developer].into_iter().find(same)
    }
}

impl Habits {
    pub fn choose(&mut self, profile: Profile) {
        let (start, panel) = match profile {
            Profile::Everyday => (Start::Drafts, Side::Files),
            Profile::Developer => (Start::Project, Side::Changes),
        };
        *self = Self { settled: true, profile: Some(profile), start, panel, hidden: profile.hidden() };
    }

    /// Once it is known whether somebody works here already, who keeps the window as it was. A first time begins calm.
    pub fn settle(&mut self, works: bool) {
        if !self.settled && !works {
            self.choose(Profile::Everyday);
            self.profile = None;
        }
        self.settled = true;
    }

    /// What a panel with nothing in it opens on, when it is not its launcher.
    pub fn surface(&self, project: Option<&Project>) -> Option<Surface> {
        match self.panel {
            Side::Launcher => None,
            Side::Changes if project.is_some_and(|project| project.repository) => Some(Surface::Changes),
            Side::Changes | Side::Files => Some(Surface::Files),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_first_time_begins_calm() {
        let (mut first, mut known) = (Habits::default(), Habits::default());
        first.settle(false);
        known.settle(true);
        assert_eq!(
            (first.start, first.panel, Profile::of(&first.hidden)),
            (Start::Drafts, Side::Files, Some(Profile::Everyday))
        );
        assert_eq!(
            (known.start, known.panel, Profile::of(&known.hidden)),
            (Start::Project, Side::Launcher, Some(Profile::Developer))
        );
        first.settle(true);
        assert_eq!(first.start, Start::Drafts, "it is settled once");
    }

    #[test]
    fn a_button_of_another_build_is_not_hidden() {
        let kept: Habits = serde_json::from_str(r#"{"hidden":["trace","gone"],"start":"drafts"}"#).expect("habits");
        assert_eq!((kept.hidden.0, kept.start), (vec![Control::Trace], Start::Drafts));
    }
}
