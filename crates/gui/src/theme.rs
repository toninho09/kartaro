//! Kartaro Light and Kartaro Dark themes, status colors and icons.
//! Doc: docs/gui/layout/look.md

use std::borrow::Cow;
use std::rc::Rc;

use std::sync::atomic::{AtomicU16, Ordering};

use gpui::{App, AssetSource, BoxShadow, Hsla, Pixels, Rgba, SharedString, Styled, Window, rgb};
use gpui_component::{ActiveTheme, Icon, Theme, ThemeMode, ThemeRegistry};
use kartaro_core::config::ThemeChoice;
use kartaro_core::{Severity, Status};

const THEMES: &str = include_str!("../themes/kartaro.json");
const LIGHT: &str = "Kartaro Light";
const DARK: &str = "Kartaro Dark";

/// The accent color of both themes.
pub const ACCENT: u32 = 0x5e6ad2;
/// The second color of the gradient of the brand mark.
pub const VIOLET: u32 = 0x8b5cf6;
const AMBER: u32 = 0xf2c94c;
const ORANGE: u32 = 0xf2994a;
pub const GREEN: u32 = 0x4cb782;
pub const RED: u32 = 0xeb5757;
/// The color of Review. The accent is only for the interaction: selection, focus, unread, main button (G-131).
const CYAN: u32 = 0x0891b2;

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
    (0xe5484d, 0xa9181d, 0xec7c7f),
    (0x6b6f76, 0x53565b, 0x9a9da3),
    (0x8b9099, 0x565a62, 0xa1a5ac),
];

// Lucide icons that the default bundle of `gpui-kit-assets` does not have.
gpui_kit_assets::icon_assets!(
    ExtraIcons,
    [
        Monitor,
        Tag,
        MessageSquare,
        Kanban,
        Link,
        CircleDot,
        ListChecks,
        Clock,
        Rocket,
        Bug,
        Database,
        Shield,
        CornerUpLeft,
        Circle,
        CircleDashed,
        CircleQuestionMark,
        Flag,
        Hash,
        Keyboard,
        Archive,
        ArchiveRestore,
        Code,
        GitBranch,
        GitMerge,
        Image,
        ArrowLeft,
        Bookmark,
        CornerDownRight,
        ListTree,
        SquareTerminal,
        Pencil,
        Workflow,
        ScanSearch,
        Gauge,
        Layers,
        ListOrdered,
        FileText,
        ScrollText,
        Wallet,
        Coins,
        GitCompare,
        BadgeCheck,
        Brain,
        Wrench,
        Server,
        GitPullRequest,
        Download,
        Send,
        BellRing,
        Users,
        SlidersHorizontal
    ]
);

/// The assets of the app: the default icon bundle of gpui-component and `ExtraIcons`.
// decisions (G-11)
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(data) => Ok(Some(data)),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut all = ExtraIcons.list(path)?;
        all.extend(gpui_kit_assets::Assets.list(path)?);
        Ok(all)
    }
}

/// Registers the Kartaro themes. Call this once, after `gpui_component::init`.
pub fn init(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(e) = registry.load_themes_from_str(THEMES) {
        eprintln!("kartaro: cannot load themes: {e}");
        return;
    }
    let light = registry.themes().get(LIGHT).cloned();
    let dark = registry.themes().get(DARK).cloned();
    let theme = Theme::global_mut(cx);
    if let Some(light) = light {
        theme.light_theme = light;
    }
    if let Some(dark) = dark {
        theme.dark_theme = dark;
    }
}

/// The base font size at 100% zoom. `FONT_SIZE` is `font.size` of `kartaro.json`.
const FONT_SIZE: f32 = 14.;

/// The zoom of the interface in percent (G-98). All windows use the same value.
static ZOOM: AtomicU16 = AtomicU16::new(100);

/// The zoom of the interface as a factor. 1.0 is the normal size.
pub fn zoom() -> f32 {
    f32::from(ZOOM.load(Ordering::Relaxed)) / 100.
}

/// A length of the interface at the current zoom. The views use it in place of `gpui::px`. For a
/// real window coordinate, use `gpui::px`.
pub fn px(value: f32) -> Pixels {
    gpui::px(value * zoom())
}

/// Sets the zoom (G-98) and the mono font of the code texts (G-137). `code_font_size` is the size
/// of the code texts before the zoom.
pub fn set_zoom(percent: u16, code_font_size: f32, cx: &mut App) {
    ZOOM.store(percent, Ordering::Relaxed);
    let theme = Theme::global_mut(cx);
    // Each change of the theme reads the sizes from these configs, thus the zoom stays.
    for config in [&mut theme.light_theme, &mut theme.dark_theme] {
        let config = Rc::make_mut(config);
        config.font_size = Some(FONT_SIZE * zoom());
        config.mono_font_size = Some(code_font_size * zoom());
    }
    let mode = theme.mode;
    Theme::change(mode, None, cx);
    cx.refresh_windows();
}

/// Applies a theme choice. `System` follows the appearance of the window.
// decisions (G-09)
pub fn apply(choice: ThemeChoice, window: Option<&mut Window>, cx: &mut App) {
    match choice {
        ThemeChoice::System => Theme::sync_system_appearance(window, cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, window, cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }
}

pub fn label(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => "System",
        ThemeChoice::Light => "Light",
        ThemeChoice::Dark => "Dark",
    }
}

pub fn hex(color: u32) -> Hsla {
    rgb(color).into()
}

const NAME_RED: u32 = 0xef4444;
/// The eight colors of the tags. Their texts use `text_color` (G-129).
const NAME_COLORS: [u32; 8] = [0x3b82f6, 0x8b5cf6, 0xec4899, NAME_RED, 0xf97316, 0xd97706, 0x22c55e, 0x14b8a6];

/// The color of a text on a tint of `base`, or on a card. A base color that is not in the table does not change.
pub fn text_color(base: Hsla, cx: &App) -> Hsla {
    text_color_of(base, cx.theme().mode.is_dark())
}

fn text_color_of(base: Hsla, dark: bool) -> Hsla {
    let c = Rgba::from(base);
    let byte = |v: f32| (v * 255.).round() as u32;
    let key = byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b);
    let found = TEXT_COLORS.iter().find(|(base, ..)| *base == key);
    found.map_or(base, |(_, on_light, on_dark)| hex(if dark { *on_dark } else { *on_light }))
}

/// A fixed color for a name. The same name always gives the same color.
// decisions (G-32)
fn name_color(name: &str) -> Hsla {
    hex(NAME_COLORS[name_hash(name) % NAME_COLORS.len()])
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

/// The name of an agent for a person: `claude-code` shows as `Claude Code`. An unknown name stays.
pub fn agent_display(name: &str) -> SharedString {
    let bin = if name == "claude-code" { "claude" } else { name };
    let found = kartaro_core::config::RUN_AGENTS.iter().find(|(b, _)| *b == bin);
    found.map_or_else(|| name.to_string().into(), |(_, label)| (*label).into())
}

/// The two letters and the color of an agent. An unknown agent has the first two letters of its
/// name and a fixed color from its name.
pub fn agent_mark(name: &str) -> (SharedString, Hsla) {
    let is = |cli: &str| name.strip_prefix(cli).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
    if let Some((_, mark, color)) = AGENT_MARKS.iter().find(|(cli, ..)| is(cli)) {
        return ((*mark).into(), hex(*color));
    }
    let letters: String = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
    (letters.to_uppercase().into(), hex(AGENT_MARKS[name_hash(name) % AGENT_MARKS.len()].2))
}

/// A fixed color for a tag (G-78). No tag is red, because red is the color of P0 (G-122).
pub fn tag_color(tag: &str) -> Hsla {
    let color = name_color(tag);
    if color == hex(NAME_RED) { hex(CYAN) } else { color }
}

/// The icon of a project from `projects.icon`, or `None` for the first letter (G-59).
pub fn project_icon(name: &str) -> Option<Icon> {
    let icon = match name {
        "folder" => gpui_kit_assets::IconName::Folder,
        "kanban" => gpui_kit_assets::IconName::Kanban,
        "rocket" => gpui_kit_assets::IconName::Rocket,
        "bug" => gpui_kit_assets::IconName::Bug,
        "globe" => gpui_kit_assets::IconName::Globe,
        "star" => gpui_kit_assets::IconName::Star,
        "book-open" => gpui_kit_assets::IconName::BookOpen,
        "bot" => gpui_kit_assets::IconName::Bot,
        "building-2" => gpui_kit_assets::IconName::Building2,
        "palette" => gpui_kit_assets::IconName::Palette,
        "database" => gpui_kit_assets::IconName::Database,
        "shield" => gpui_kit_assets::IconName::Shield,
        _ => return None,
    };
    Some(Icon::new(icon))
}

/// The color of the status dot of a column, a card or the task dialog.
pub fn status_color(status: Status, cx: &App) -> Hsla {
    match status {
        Status::Backlog | Status::Archived => cx.theme().muted_foreground.opacity(0.6),
        Status::Todo => cx.theme().muted_foreground,
        Status::Doing => hex(AMBER),
        Status::AwaitingHuman => hex(ORANGE),
        Status::Review => hex(CYAN),
        Status::Done => hex(GREEN),
    }
}

/// The Lucide icon of a status (G-78).
pub fn status_icon_name(status: Status) -> gpui_kit_assets::IconName {
    use gpui_kit_assets::IconName as Lucide;
    match status {
        Status::Backlog => Lucide::CircleDashed,
        Status::Todo => Lucide::Circle,
        Status::Doing => Lucide::LoaderCircle,
        Status::AwaitingHuman => Lucide::CircleQuestionMark,
        Status::Review => Lucide::Eye,
        Status::Done => Lucide::CircleCheck,
        Status::Archived => Lucide::Archive,
    }
}

/// The icon of a status, in the color of the status (G-78).
pub fn status_icon(status: Status, cx: &App) -> Icon {
    Icon::new(status_icon_name(status)).text_color(status_color(status, cx))
}

/// The shadow of a card at rest (G-78).
pub fn card_shadow(cx: &App) -> Vec<BoxShadow> {
    let alpha = if cx.theme().mode.is_dark() { 0.35 } else { 0.06 };
    vec![BoxShadow::new(px(0.), px(1.), gpui::black().opacity(alpha)).blur_radius(px(2.))]
}

/// The shadow of a card under the mouse, of a drag preview, of a toast and of a popup (G-78).
pub fn lifted_shadow(cx: &App) -> Vec<BoxShadow> {
    let alpha = if cx.theme().mode.is_dark() { 0.5 } else { 0.12 };
    vec![
        BoxShadow::new(px(0.), px(4.), gpui::black().opacity(alpha)).blur_radius(px(12.)),
        BoxShadow::new(px(0.), px(1.), gpui::black().opacity(alpha * 0.6)).blur_radius(px(3.)),
    ]
}

/// A ring of light around a selected element, in `color` (G-78).
pub fn focus_glow(color: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), color.opacity(0.28)).spread_radius(px(3.))]
}

/// The color of a priority mark. `None` is for a task without a priority.
pub fn priority_color(priority: Option<u8>, cx: &App) -> Hsla {
    match priority {
        Some(0) => hex(RED),
        Some(1) => hex(ORANGE),
        Some(2) => hex(AMBER),
        _ => cx.theme().muted_foreground,
    }
}

/// The color of the orange mark for questions to the human.
pub fn question_color() -> Hsla {
    hex(ORANGE)
}

/// The text and the color of the severity of a review point (P-c140). The colors are the colors
/// of the priorities: blocker is red, major is orange and minor is amber.
pub fn severity_mark(severity: Severity) -> (&'static str, Hsla) {
    match severity {
        Severity::Blocker => ("Blocker", hex(RED)),
        Severity::Major => ("Major", hex(ORANGE)),
        Severity::Minor => ("Minor", hex(AMBER)),
    }
}

/// A stable color for the square of a project in the sidebar.
pub fn project_color(key: &str) -> Hsla {
    hex(project_color_hex(key))
}

/// The color of a project: its `color` when set, else the stable color of the key (G-62).
pub fn project_color_of(key: &str, color: &str) -> Hsla {
    parse_hex(color).unwrap_or_else(|| project_color(key))
}

/// The color that `project_color` gives to `key`, as `#rrggbb`.
fn project_color_hex(key: &str) -> u32 {
    let sum = key.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    parse_hex_u32(kartaro_core::PROJECT_COLORS[sum % kartaro_core::PROJECT_COLORS.len()]).unwrap_or(ACCENT)
}

/// The color of `#rrggbb`, or `None` when the text is not a color.
pub fn parse_hex(text: &str) -> Option<Hsla> {
    parse_hex_u32(text).map(hex)
}

fn parse_hex_u32(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_project_icon_has_an_icon() {
        for name in kartaro_core::PROJECT_ICONS {
            assert!(project_icon(name).is_some(), "{name} has no icon");
        }
    }

    #[test]
    fn tag_color_is_stable() {
        assert_eq!(tag_color("bug"), tag_color("bug"));
    }

    #[test]
    fn no_tag_is_red() {
        for tag in ["docs", "ux"] {
            assert_eq!(name_color(tag), hex(NAME_RED));
            assert_eq!(tag_color(tag), hex(CYAN));
        }
    }

    #[test]
    fn each_severity_has_its_label_and_color() {
        assert_eq!(severity_mark(Severity::Blocker), ("Blocker", hex(RED)));
        assert_eq!(severity_mark(Severity::Major), ("Major", hex(ORANGE)));
        assert_eq!(severity_mark(Severity::Minor), ("Minor", hex(AMBER)));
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
            assert!(![RED, NAME_RED, ORANGE, AMBER, GREEN, CYAN, ACCENT].map(hex).contains(&color), "{name}");
        }
    }

    /// The relative luminance of WCAG 2.
    fn luminance(c: Rgba) -> f32 {
        let part = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
    }

    #[test]
    fn texts_on_tints_have_enough_contrast() {
        // The card and the column of each theme (`kartaro.json`).
        for (dark, surfaces) in [(false, [0xffffff, 0xf1f1f4]), (true, [0x1a1b1f, 0x141518])] {
            let tags = NAME_COLORS.into_iter().chain(AGENT_MARKS.map(|(.., color)| color));
            for base in TEXT_COLORS.map(|(base, ..)| base).into_iter().chain(tags) {
                let text = luminance(text_color_of(hex(base), dark).into());
                for surface in surfaces {
                    for tint in [0., 0.14, 0.2] {
                        let back = luminance(Rgba::from(hex(surface).blend(hex(base).opacity(tint))));
                        let ratio = (text.max(back) + 0.05) / (text.min(back) + 0.05);
                        assert!(ratio >= 4.5, "{base:06x} dark={dark} tint={tint}: {ratio}");
                    }
                }
            }
        }
    }

    #[test]
    fn parse_hex_reads_rrggbb_only() {
        assert_eq!(parse_hex("#ff0000"), Some(hex(0xff0000)));
        assert_eq!(parse_hex("ff0000"), None);
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn project_color_uses_the_color_or_the_key() {
        assert_eq!(project_color_of("api", "#00ff00"), hex(0x00ff00));
        assert_eq!(project_color_of("api", ""), project_color("api"));
        assert_eq!(project_color("api"), project_color("api"));
        // The color of a key is one of the project colors.
        let colors: Vec<_> = kartaro_core::PROJECT_COLORS.iter().filter_map(|c| parse_hex(c)).collect();
        for key in ["api", "web", "ios", "infra"] {
            assert!(colors.contains(&project_color(key)), "{key}");
        }
    }

    #[test]
    fn labels_and_icons() {
        assert_eq!(label(ThemeChoice::Light), "Light");
        assert_eq!(label(ThemeChoice::Dark), "Dark");
        assert_eq!(label(ThemeChoice::System), "System");
        let names: std::collections::HashSet<_> = Status::ALL.iter().map(|s| status_icon_name(*s).path()).collect();
        assert_eq!(names.len(), Status::ALL.len(), "each status has its icon");
        assert!(project_icon("none").is_none());
        assert_eq!(question_color(), hex(ORANGE));
        assert_eq!(focus_glow(hex(RED)).len(), 1);
    }
}
