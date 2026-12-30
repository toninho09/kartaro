//! The keyboard shortcuts.
//! Doc: docs/gui/input.md

use super::*;

// decisions (G-02, G-22)
pub fn bindings() -> Vec<KeyBinding> {
    // A text field in the board (the search of Archived, G-92) gets its keys, not the shortcuts.
    let board = Some("Board && !Input");
    let plan = Some("Plan && !Input && !Terminal");
    let mut bindings = vec![
        KeyBinding::new("k", Up, board),
        KeyBinding::new("j", Down, board),
        KeyBinding::new("h", Left, board),
        KeyBinding::new("l", Right, board),
        KeyBinding::new("up", Up, board),
        KeyBinding::new("down", Down, board),
        KeyBinding::new("left", Left, board),
        KeyBinding::new("right", Right, board),
        KeyBinding::new("n", NewCard, board),
        KeyBinding::new("/", Search, board),
        KeyBinding::new("m", MoveCard, board),
        KeyBinding::new("enter", OpenDetail, board),
        KeyBinding::new("i", Inbox, board),
        KeyBinding::new("r", ToReview, board),
        KeyBinding::new("shift-a", Approve, board),
        KeyBinding::new("shift-r", RequestChanges, board),
        KeyBinding::new("u", MyTasks, board),
        KeyBinding::new("a", Agents, board),
        KeyBinding::new(primary_key!("z"), Undo, board),
        KeyBinding::new("p", SwitchProject, board),
        KeyBinding::new("x", SelectCard, board),
        KeyBinding::new("?", Help, board),
        KeyBinding::new(primary_key!("/"), Help, None),
        KeyBinding::new("up", Up, plan),
        KeyBinding::new("down", Down, plan),
        KeyBinding::new("left", Left, plan),
        KeyBinding::new("right", Right, plan),
        KeyBinding::new("space", SelectCard, plan),
        KeyBinding::new("enter", OpenDetail, plan),
        KeyBinding::new("?", Help, plan),
        KeyBinding::new("up", Up, Some("Palette")),
        KeyBinding::new("down", Down, Some("Palette")),
        KeyBinding::new("escape", Close, None),
        KeyBinding::new(primary_key!("k"), Palette, None),
        KeyBinding::new(primary_key!("q"), Quit, None),
        // `+` is shift-= on many keyboards, and its own key on others.
        KeyBinding::new(primary_key!("="), ZoomIn, None),
        KeyBinding::new(primary_key!("+"), ZoomIn, None),
        KeyBinding::new(primary_key!("shift-="), ZoomIn, None),
        KeyBinding::new(primary_key!("-"), ZoomOut, None),
        KeyBinding::new(primary_key!("0"), ZoomReset, None),
        // A terminal gets escape, tab and shift-tab: vim and the shells need them (G-87).
        KeyBinding::new("escape", gpui::NoAction, Some("Terminal")),
        // gpui-component binds tab and shift-tab to move the focus. A terminal sends them to
        // the shell, for completion.
        KeyBinding::new("tab", gpui::NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", gpui::NoAction, Some("Terminal")),
        // A dialog binds enter to its confirm action. The terminal of a task is in a dialog (G-90).
        KeyBinding::new("enter", gpui::NoAction, Some("Terminal")),
        // gpui-component also binds cmd-c. The terminal copies its own selection.
        KeyBinding::new("cmd-c", gpui::NoAction, Some("Terminal")),
        KeyBinding::new(primary_key!("shift-s"), Screenshot, None),
    ];
    // The number of a project in the switcher (G-159).
    const NUMBERS: [&str; 9] = [
        primary_key!("1"),
        primary_key!("2"),
        primary_key!("3"),
        primary_key!("4"),
        primary_key!("5"),
        primary_key!("6"),
        primary_key!("7"),
        primary_key!("8"),
        primary_key!("9"),
    ];
    bindings.extend(NUMBERS.iter().enumerate().map(|(i, key)| KeyBinding::new(key, OpenProject(i + 1), None)));
    // On Linux the shortcuts of the app use ctrl. In a terminal, these keys go to the shell (G-95).
    bindings
        .extend(crate::platform::SHELL_KEYS.iter().map(|key| KeyBinding::new(key, gpui::NoAction, Some("Terminal"))));
    bindings
}

#[cfg(test)]
mod binding_tests {
    /// `KeyBinding::new` panics on a key that it cannot read.
    #[test]
    fn all_bindings_parse() {
        assert!(!super::bindings().is_empty());
    }

    /// The keys that a dialog or the window binds must go to the program of the terminal.
    #[test]
    fn a_terminal_in_a_dialog_gets_its_keys() {
        use gpui::{KeyBinding, KeyContext, Keymap, Keystroke};
        let mut keymap = Keymap::default();
        // The bindings of gpui-component come first.
        keymap.add_bindings(["enter", "escape"].map(|k| KeyBinding::new(k, super::Close, Some("Dialog"))));
        keymap.add_bindings(super::bindings());
        let context = |names: &[&str]| names.iter().map(|n| KeyContext::parse(n).unwrap()).collect::<Vec<_>>();
        for key in ["enter", "escape", "tab", "shift-tab"] {
            let key = [Keystroke::parse(key).unwrap()];
            let found = |names: &[&str]| keymap.bindings_for_input(&key, &context(names)).0.len();
            assert_eq!(found(&["Dialog", "TaskDialog", "Terminal"]), 0, "{key:?}");
        }
        let enter = [Keystroke::parse("enter").unwrap()];
        assert_eq!(keymap.bindings_for_input(&enter, &context(&["Dialog", "TaskDialog"])).0.len(), 1);
    }
}
