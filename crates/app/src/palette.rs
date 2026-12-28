//! The colors of the themes, of a status, a priority, a tag, an agent and a project, as `0xrrggbb`. The GUI
//! and the web interface change them to the colors of their own.

use kartaro_core::{PROJECT_COLORS, Status};

/// The labels of `PROJECT_COLORS` (G-62).
pub const COLOR_NAMES: [&str; 8] = ["Accent", "Green", "Orange", "Red", "Cyan", "Purple", "Yellow", "Gray"];

// Each color of the core has a label.
const _: () = assert!(COLOR_NAMES.len() == PROJECT_COLORS.len());

/// The themes "Kartaro Light" and "Kartaro Dark", in the format of `gpui-component`.
pub const THEMES: &str = include_str!("../themes/kartaro.json");

/// The accent color of both themes.
pub const ACCENT: u32 = 0x5e6ad2;
/// The second color of the gradient of the brand mark.
pub const VIOLET: u32 = 0x8b5cf6;
pub const AMBER: u32 = 0xf2c94c;
pub const ORANGE: u32 = 0xf2994a;
pub const GREEN: u32 = 0x4cb782;
pub const RED: u32 = 0xeb5757;
/// `danger` of `kartaro.json`: a failed run, a conflict.
pub const DANGER: u32 = 0xe5484d;
/// The color of Review. The accent is only for the interaction: selection, focus, unread, main button (G-131).
pub const CYAN: u32 = 0x0891b2;

/// Base color, its text color in the light theme and in the dark theme (G-129). Each text color has
/// a contrast of 4.5:1 or more on a tint of 20% of the base color, on a card and on a column.
const TEXT_COLORS: [(u32, u32, u32); 24] = [
    (0x3b82f6, 0x094fc2, 0x6ca1f8),
    (VIOLET, 0x5c1af2, 0xad8cf9),
    (0xec4899, 0xa6115b, 0xf176b3),
    (0xf97316, 0x953f04, 0xfa8534),
    (0xd97706, 0x864904, 0xf58607),
    (0x22c55e, 0x126932, 0x22c55e),
    (0x14b8a6, 0x0b655b, 0x14bca9),
    (CYAN, 0x055e74, 0x0aaed5),
    (0x65a30d, 0x3d6308, 0x71b60f),
    (0xc026d3, 0x8b1b98, 0xd870e5),
    (0xa16207, 0x7a4a05, 0xde870a),
    (0x64748b, 0x475569, 0x94a3b8),
    (0x0369a1, 0x07547f, 0x38bdf8),
    (0x047857, 0x065f46, 0x34d399),
    (0x78716c, 0x57534e, 0xa8a29e),
    (ACCENT, 0x3746c6, 0x8f98e0),
    (ORANGE, 0x924a0b, 0xf2994a),
    (AMBER, 0x795e09, 0xf2c94c),
    (GREEN, 0x2a6749, 0x58bc8a),
    (RED, 0xad1515, 0xf07f7f),
    (NAME_RED, 0xac0f0f, 0xf47979),
    // `danger` and `muted.foreground` of `kartaro.json`.
    (DANGER, 0xa9181d, 0xec7c7f),
    (0x6b6f76, 0x53565b, 0x9a9da3),
    (0x8b9099, 0x565a62, 0xa1a5ac),
];

const NAME_RED: u32 = 0xef4444;
/// The eight colors of the tags. Their texts use `text_color` (G-129).
const NAME_COLORS: [u32; 8] = [0x3b82f6, 0x8b5cf6, 0xec4899, NAME_RED, 0xf97316, 0xd97706, 0x22c55e, 0x14b8a6];

/// The color of a text on a tint of `base`, or on a card. `None`: `base` is not in the table and has no other
/// color for its text.
pub fn text_color(base: u32, dark: bool) -> Option<u32> {
    let (_, on_light, on_dark) = TEXT_COLORS.iter().find(|(key, ..)| *key == base)?;
    Some(if dark { *on_dark } else { *on_light })
}

/// The base colors that have another color for their text.
pub fn base_colors() -> impl Iterator<Item = u32> {
    TEXT_COLORS.iter().map(|(base, ..)| *base)
}

/// A fixed color for a name. The same name always gives the same color.
fn name_color(name: &str) -> u32 {
    NAME_COLORS[name_hash(name) % NAME_COLORS.len()]
}

fn name_hash(name: &str) -> usize {
    let mut hash: u32 = 0;
    for byte in name.bytes() {
        hash = u32::from(byte).wrapping_add(hash << 6).wrapping_add(hash << 16).wrapping_sub(hash);
    }
    hash as usize
}

/// The mark of each agent CLI: the start of its name, two letters and a color (G-130). `claude` and
/// `claude-code` are the same CLI. No color is red, and no color is the color of a status.
const AGENT_MARKS: [(&str, &str, u32); 11] = [
    ("claude", "CC", 0xec4899),
    ("codex", "CX", 0x14b8a6),
    ("gemini", "GE", 0x3b82f6),
    ("opencode", "OC", 0x65a30d),
    ("agy", "AG", 0xc026d3),
    ("cursor", "CU", 0xa16207),
    ("commandcode", "CM", 0x64748b),
    ("copilot", "CP", 0x0369a1),
    ("junie", "JU", 0x047857),
    ("grok", "GK", 0x78716c),
    ("pi", "PI", VIOLET),
];

/// The two letters and the color of an agent. An unknown agent has the first two letters of its
/// name and a fixed color from its name.
pub fn agent_mark(name: &str) -> (String, u32) {
    let is = |cli: &str| name.strip_prefix(cli).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
    if let Some((_, mark, color)) = AGENT_MARKS.iter().find(|(cli, ..)| is(cli)) {
        return ((*mark).into(), *color);
    }
    let letters: String = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
    (letters.to_uppercase(), AGENT_MARKS[name_hash(name) % AGENT_MARKS.len()].2)
}

/// A fixed color for a tag (G-78). No tag is red, because red is the color of P0 (G-122).
pub fn tag_color(tag: &str) -> u32 {
    let color = name_color(tag);
    if color == NAME_RED { CYAN } else { color }
}

/// The color of a status. `None`: the muted color of the theme.
pub fn status_color(status: Status) -> Option<u32> {
    match status {
        Status::Backlog | Status::Todo | Status::Archived => None,
        Status::Doing => Some(AMBER),
        Status::AwaitingHuman => Some(ORANGE),
        Status::Review => Some(CYAN),
        Status::Done => Some(GREEN),
    }
}

/// The color of a priority mark. `None`: the muted color of the theme.
pub fn priority_color(priority: Option<u8>) -> Option<u32> {
    match priority {
        Some(0) => Some(RED),
        Some(1) => Some(ORANGE),
        Some(2) => Some(AMBER),
        _ => None,
    }
}

/// The color of a project: its `color` when set, else a stable color from the key (G-62).
pub fn project_color(key: &str, color: &str) -> u32 {
    let sum = key.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    let own = || parse_hex(PROJECT_COLORS[sum % PROJECT_COLORS.len()]);
    parse_hex(color).or_else(own).unwrap_or(ACCENT)
}

/// The color of `#rrggbb`, or `None` when the text is not a color.
pub fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_tag_is_red() {
        for tag in ["docs", "ux"] {
            assert_eq!(name_color(tag), NAME_RED);
            assert_eq!(tag_color(tag), CYAN);
        }
        assert_eq!(tag_color("bug"), tag_color("bug"));
    }

    #[test]
    fn agent_marks_are_distinct_and_never_red() {
        let names = [
            "pi",
            "codex",
            "claude",
            "gemini",
            "opencode",
            "agy",
            "cursor-agent",
            "commandcode",
            "copilot",
            "junie",
            "grok",
        ];
        for (i, a) in names.iter().enumerate() {
            for b in &names[i + 1..] {
                assert_ne!(agent_mark(a).0, agent_mark(b).0, "{a} and {b} have the same letters");
                assert_ne!(agent_mark(a).1, agent_mark(b).1, "{a} and {b} have the same color");
            }
        }
        assert_eq!(agent_mark("claude"), agent_mark("claude-code"));
        // Only the full name of a CLI counts, not its first letters.
        assert_eq!(agent_mark("pilot").0, "PI");
        assert_eq!(agent_mark("aider").0, "AI");
        assert_eq!(agent_mark("aider"), agent_mark("aider"));
        for name in ["aider", "goose", "x", "", "docs", "ux"] {
            let (_, color) = agent_mark(name);
            assert!(![RED, NAME_RED, ORANGE, AMBER, GREEN, CYAN, ACCENT].contains(&color), "{name}");
        }
    }

    /// The red, green and blue parts, from 0 to 1.
    fn parts(color: u32) -> [f32; 3] {
        [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.)
    }

    /// The relative luminance of WCAG 2.
    fn luminance(color: [f32; 3]) -> f32 {
        let [r, g, b] = color.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn texts_on_tints_have_enough_contrast() {
        // The card and the column of each theme (`kartaro.json`).
        for (dark, surfaces) in [(false, [0xffffff, 0xf1f1f4]), (true, [0x1a1b1f, 0x141518])] {
            let tags = NAME_COLORS.into_iter().chain(AGENT_MARKS.map(|(.., color)| color));
            for base in base_colors().chain(tags) {
                let text = luminance(parts(text_color(base, dark).unwrap_or(base)));
                for surface in surfaces {
                    for tint in [0., 0.14, 0.2] {
                        let (under, over) = (parts(surface), parts(base));
                        let back = luminance(std::array::from_fn(|i| under[i] * (1. - tint) + over[i] * tint));
                        let ratio = (text.max(back) + 0.05) / (text.min(back) + 0.05);
                        assert!(ratio >= 4.5, "{base:06x} dark={dark} tint={tint}: {ratio}");
                    }
                }
            }
        }
    }

    #[test]
    fn parse_hex_reads_rrggbb_only() {
        assert_eq!(parse_hex("#ff0000"), Some(0xff0000));
        for text in ["ff0000", "#fff", "#gg0000", ""] {
            assert_eq!(parse_hex(text), None, "{text}");
        }
    }

    #[test]
    fn project_color_uses_the_color_or_the_key() {
        assert_eq!(project_color("api", "#00ff00"), 0x00ff00);
        assert_eq!(project_color("api", ""), project_color("api", "no color"));
        // The color of a key is one of the project colors.
        let colors: Vec<_> = PROJECT_COLORS.iter().filter_map(|c| parse_hex(c)).collect();
        for key in ["api", "web", "ios", "infra"] {
            assert!(colors.contains(&project_color(key, "")), "{key}");
        }
    }

    #[test]
    fn each_mark_of_a_card_has_its_color() {
        let colors: Vec<_> = Status::ALL.iter().filter_map(|s| status_color(*s)).collect();
        assert_eq!(colors, [AMBER, ORANGE, CYAN, GREEN]);
        assert_eq!([0, 1, 2, 3].map(|p| priority_color(Some(p))), [Some(RED), Some(ORANGE), Some(AMBER), None]);
        assert_eq!(priority_color(None), None);
    }
}
