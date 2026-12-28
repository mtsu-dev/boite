//! The commands by what they are about. Each is in one group.

use super::Text;
use crate::chords;

pub const ALL: [(Text, &[&str]); 6] = [
    (
        Text("General", "Général"),
        &[
            "new-thread",
            "palette",
            "focus-composer",
            "region-next",
            "region-previous",
            "sidebar",
            "panel",
            "settings",
            "tour",
            "providers",
            "appearance",
            "add-project",
            "import-session",
            "pair",
            chords::WHEEL,
        ],
    ),
    (
        Text("Side panel", "Panneau latéral"),
        &["terminal", "browser", "changes", "files", "tasks", "trace", "close-surface"],
    ),
    (
        Text("Terminal", "Terminal"),
        &[
            "terminal-new",
            "terminal-split",
            "terminal-split-vertical",
            "terminal-close",
            "terminal-find",
            "terminal-history",
            "terminal-previous-command",
            "terminal-next-command",
            "terminal-next-tab",
            "terminal-previous-tab",
        ],
    ),
    (
        Text("Conversation and composer", "Conversation et message"),
        &[
            "send-and-draft",
            "stash",
            "pin",
            "rename",
            "retitle",
            "archive",
            "reopen-thread",
            "copy-answer",
            "find",
            "composer-model",
            "composer-effort",
            "composer-mode",
            "composer-attach",
        ],
    ),
    (
        Text("Go to a conversation", "Aller à une conversation"),
        &[
            "thread-previous",
            "thread-next",
            "waiting-previous",
            "waiting-next",
            "project-previous",
            "project-next",
            "thread-1",
            "thread-2",
            "thread-3",
            "thread-4",
            "thread-5",
            "thread-6",
            "thread-7",
            "thread-8",
            "thread-9",
        ],
    ),
    (Text("Theme", "Thème"), &["theme-dark", "theme-light", "theme-system"]),
];

#[cfg(test)]
mod tests {
    use crate::chords::Chords;

    #[test]
    fn every_command_is_in_one_group() {
        let mut listed: Vec<_> = super::ALL.iter().flat_map(|(_, commands)| *commands).copied().collect();
        let chords = Chords::default();
        let mut known: Vec<_> = chords.all().map(|(id, _)| id).collect();
        listed.sort_unstable();
        known.sort_unstable();
        assert_eq!(listed, known);
    }
}
