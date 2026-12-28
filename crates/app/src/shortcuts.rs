//! The table of the keyboard shortcuts for the help. `docs/gui/input.md` is the reference.

/// The keys of a row in the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Web {
    /// The same keys as in the GUI.
    Same,
    /// Other keys, because the browser uses the keys of the GUI.
    Keys(&'static [&'static str]),
    /// The browser does it, or it does not apply.
    No,
}

pub struct Row {
    /// `secondary` is cmd on macOS, and ctrl on the other systems. A text with a space is a label as it is.
    pub keys: &'static [&'static str],
    pub text: &'static str,
    pub web: Web,
}

pub struct Section {
    pub title: &'static str,
    pub rows: &'static [Row],
}

const fn row(keys: &'static [&'static str], text: &'static str) -> Row {
    Row { keys, text, web: Web::Same }
}

pub const SECTIONS: &[Section] = &[
    Section {
        title: "Board",
        rows: &[
            row(&["h j k l", "↑ ↓ ← →"], "Move the selection"),
            row(&["enter"], "Open the task dialog"),
            row(&["n"], "Open the New card dialog (status todo)"),
            row(&["/"], "Focus the search box"),
            row(&["m"], "Palette with \"Move to …\" commands"),
            row(&["i"], "Show \"Waiting for me\""),
            row(&["r"], "Show \"To review\""),
            row(&["u"], "Show \"My tasks\""),
            row(&["a"], "Show \"Agents\""),
            row(&["p"], "Switch the project"),
            Row {
                keys: &["secondary-1", "secondary-9"],
                text: "Open the project 1 to 9 of the switcher",
                web: Web::Keys(&["1 – 9"]),
            },
            row(&["shift-a"], "Approve the card in Review"),
            row(&["shift-r"], "Request changes on the card in Review"),
            row(&["secondary-z"], "Undo the last change"),
            row(&["x"], "Select or unselect the focused card"),
            row(&["?"], "Show this help"),
        ],
    },
    Section {
        title: "Task dialog",
        rows: &[
            row(&["j", "k", "up", "down"], "Next or previous card of the same column"),
            row(&["shift-a", "shift-r"], "Approve, or request changes (card in Review)"),
            row(&["escape"], "Close the dialog"),
        ],
    },
    Section {
        title: "Plan",
        rows: &[
            row(&["up", "down", "left", "right"], "Select a card"),
            row(&["space"], "Create the card or leave it out"),
            row(&["enter"], "Edit the card"),
            row(&["escape"], "Go back"),
        ],
    },
    Section {
        title: "Palette",
        rows: &[
            row(&["up", "down"], "Select a command"),
            row(&["enter"], "Run the command"),
            row(&["escape"], "Close the palette"),
        ],
    },
    Section {
        title: "General",
        rows: &[
            row(&["secondary-k"], "Command palette"),
            row(&["secondary-/", "?"], "Keyboard shortcuts"),
            Row { keys: &["secondary-=", "secondary--"], text: "Zoom in and out", web: Web::No },
            Row { keys: &["secondary-0"], text: "Normal size", web: Web::No },
            Row { keys: &["secondary-q"], text: "Quit", web: Web::No },
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_is_one_time_in_its_section() {
        assert_eq!(row(&["x"], "Select").web, Web::Same);
        for section in SECTIONS {
            let mut keys: Vec<&str> = section.rows.iter().flat_map(|r| r.keys).copied().collect();
            let all = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), all, "{}", section.title);
            assert!(section.rows.iter().all(|r| !r.keys.is_empty() && !r.text.is_empty()), "{}", section.title);
        }
    }
}
