//! The bytes that the terminal gets for keys, paste and the wheel.
//! Doc: docs/gui/agents/workflow.md

use super::*;

/// The bytes of a paste. With bracketed paste mode the program gets the text between markers.
pub(super) fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        // The text must not end the paste early. One removal can join the parts of a new marker,
        // so no ESC stays in the text.
        let clean = text.replace('\x1b', "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// The bytes that a wheel move sends to the program, or `None` when the view scrolls its history.
/// `lines` is positive for a move up. `col` and `row` are the cell under the mouse, from 0.
pub(super) fn wheel_bytes(mode: TermMode, lines: i32, col: usize, row: usize) -> Option<Vec<u8>> {
    let up = lines > 0;
    let one = if mode.intersects(TermMode::MOUSE_MODE) {
        // The program asks for the mouse (Claude Code in full screen, tmux, htop): button 64 or 65.
        let button = if up { 64 } else { 65 };
        if mode.contains(TermMode::SGR_MOUSE) {
            format!("\x1b[<{button};{};{}M", col + 1, row + 1).into_bytes()
        } else {
            // The old format has one byte for each value, thus at most 223.
            let byte = |n: usize| (n.min(222) + 33) as u8;
            vec![0x1b, b'[', b'M', button + 32, byte(col), byte(row)]
        }
    } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        // A full screen program with no mouse (less, vim) gets arrow keys.
        let start = if mode.contains(TermMode::APP_CURSOR) { b'O' } else { b'[' };
        vec![0x1b, start, if up { b'A' } else { b'B' }]
    } else {
        return None;
    };
    Some(one.repeat(lines.unsigned_abs() as usize))
}

/// The bytes that a key sends, or `None` for plain text (the input handler sends it) and for
/// keys that the terminal does not use.
// decisions (G-139)
pub(crate) fn key_bytes(ks: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = &ks.modifiers;
    // The xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl.
    let param = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let csi = |end: char| -> Vec<u8> {
        if param > 1 {
            format!("\x1b[1;{param}{end}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{end}").into_bytes()
        } else {
            format!("\x1b[{end}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if param > 1 { format!("\x1b[{n};{param}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };
    let esc = |bytes: &[u8]| -> Vec<u8> { if m.alt { [b"\x1b", bytes].concat() } else { bytes.to_vec() } };
    // F1 to F4 alone keep ESC O in both cursor modes; with a modifier they use the xterm form.
    let ss = |end: char| -> Vec<u8> {
        if param > 1 { format!("\x1b[1;{param}{end}").into_bytes() } else { format!("\x1bO{end}").into_bytes() }
    };
    let bytes = match ks.key.as_str() {
        // Shift+Enter and Ctrl+Enter send \n (Ctrl+J): the agent CLIs break the line with it.
        // ESC CR is wrong: ESC leaves the insert mode of vim. The shells run \n as Enter.
        "enter" if m.alt => esc(b"\r"),
        "enter" if m.shift || m.control => b"\n".to_vec(),
        "enter" => b"\r".to_vec(),
        "backspace" if m.control => esc(b"\x08"),
        "backspace" => esc(b"\x7f"),
        "tab" if m.shift => b"\x1b[Z".to_vec(),
        "tab" => esc(b"\t"),
        "escape" => esc(b"\x1b"),
        "space" if m.control => b"\x00".to_vec(),
        "space" if m.alt => b"\x1b ".to_vec(),
        "up" => csi('A'),
        "down" => csi('B'),
        "right" => csi('C'),
        "left" => csi('D'),
        "home" => csi('H'),
        "end" => csi('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => ss('P'),
        "f2" => ss('Q'),
        "f3" => ss('R'),
        "f4" => ss('S'),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        key if m.control && key.chars().count() == 1 => {
            let c = key.chars().next()?.to_ascii_lowercase();
            let code = match c {
                'a'..='z' => c as u8 - b'a' + 1,
                '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '/' | '_' | '-' | '7' => 0x1f,
                _ => return None,
            };
            esc(&[code])
        }
        // Option is Meta: ESC and the key, not the special char of macOS (option-b gives "∫").
        key if m.alt && key.chars().count() == 1 => {
            let key = if m.shift { key.to_uppercase() } else { key.to_string() };
            esc(key.as_bytes())
        }
        _ => return None,
    };
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: &'static str, app_cursor: bool) -> Option<Vec<u8>> {
        key_bytes(&Keystroke::parse(key).unwrap(), app_cursor)
    }

    #[test]
    fn named_keys() {
        assert_eq!(bytes("enter", false).unwrap(), b"\r");
        assert_eq!(bytes("backspace", false).unwrap(), b"\x7f");
        assert_eq!(bytes("escape", false).unwrap(), b"\x1b");
        assert_eq!(bytes("shift-tab", false).unwrap(), b"\x1b[Z");
        assert_eq!(bytes("pageup", false).unwrap(), b"\x1b[5~");
        assert_eq!(bytes("f5", false).unwrap(), b"\x1b[15~");
    }

    #[test]
    fn arrows_follow_the_cursor_mode_and_the_modifiers() {
        assert_eq!(bytes("up", false).unwrap(), b"\x1b[A");
        assert_eq!(bytes("up", true).unwrap(), b"\x1bOA");
        assert_eq!(bytes("shift-right", false).unwrap(), b"\x1b[1;2C");
        assert_eq!(bytes("ctrl-left", true).unwrap(), b"\x1b[1;5D");
    }

    #[test]
    fn enter_breaks_the_line_with_a_modifier() {
        assert_eq!(bytes("shift-enter", false).unwrap(), b"\n");
        assert_eq!(bytes("ctrl-enter", false).unwrap(), b"\n");
        assert_eq!(bytes("ctrl-shift-enter", false).unwrap(), b"\n");
        assert_eq!(bytes("alt-shift-enter", false).unwrap(), b"\x1b\r");
    }

    #[test]
    fn f1_to_f4_keep_their_modifiers() {
        assert_eq!(bytes("f1", false).unwrap(), b"\x1bOP");
        assert_eq!(bytes("f1", true).unwrap(), b"\x1bOP");
        assert_eq!(bytes("f4", true).unwrap(), b"\x1bOS");
        assert_eq!(bytes("shift-f1", false).unwrap(), b"\x1b[1;2P");
        assert_eq!(bytes("alt-f2", false).unwrap(), b"\x1b[1;3Q");
        assert_eq!(bytes("ctrl-f3", false).unwrap(), b"\x1b[1;5R");
        assert_eq!(bytes("ctrl-shift-f4", false).unwrap(), b"\x1b[1;6S");
    }

    #[test]
    fn ctrl_slash_is_undo() {
        assert_eq!(bytes("ctrl-/", false).unwrap(), [0x1f]);
    }

    #[test]
    fn control_and_meta_keys() {
        assert_eq!(bytes("ctrl-c", false).unwrap(), [3]);
        assert_eq!(bytes("ctrl-d", false).unwrap(), [4]);
        assert_eq!(bytes("ctrl-[", false).unwrap(), [0x1b]);
        assert_eq!(bytes("alt-b", false).unwrap(), b"\x1bb");
        assert_eq!(bytes("alt-enter", false).unwrap(), b"\x1b\r");
    }

    #[test]
    fn plain_text_goes_to_the_input_handler() {
        assert_eq!(bytes("a", false), None);
        assert_eq!(bytes("shift-a", false), None);
        assert_eq!(bytes("cmd-v", false), None);
    }

    #[test]
    fn the_wheel_goes_to_the_program_that_asks_for_it() {
        let alt = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        let mouse = alt | TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(wheel_bytes(TermMode::ALTERNATE_SCROLL, 2, 0, 0), None);
        assert_eq!(wheel_bytes(alt, 2, 0, 0).unwrap(), b"\x1b[A\x1b[A");
        assert_eq!(wheel_bytes(alt | TermMode::APP_CURSOR, -1, 0, 0).unwrap(), b"\x1bOB");
        assert_eq!(wheel_bytes(mouse | TermMode::SGR_MOUSE, 1, 4, 9).unwrap(), b"\x1b[<64;5;10M");
        assert_eq!(wheel_bytes(mouse | TermMode::SGR_MOUSE, -2, 0, 0).unwrap(), b"\x1b[<65;1;1M\x1b[<65;1;1M");
        assert_eq!(wheel_bytes(mouse, 1, 0, 500).unwrap(), [0x1b, b'[', b'M', 96, 33, 255]);
    }

    #[test]
    fn paste_modes() {
        assert_eq!(paste_bytes("a\nb", false), b"a\rb");
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~x[201~y\x1b[201~");
        assert_eq!(paste_bytes("\x1b[201\x1b[201~~\r", true), b"\x1b[200~[201[201~~\r\x1b[201~");
    }
}
