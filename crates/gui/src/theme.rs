//! Kartaro Light and Kartaro Dark themes, status colors and icons.

use std::borrow::Cow;
use std::rc::Rc;

use std::sync::atomic::{AtomicU16, Ordering};

use gpui::{App, AssetSource, BoxShadow, Hsla, Pixels, SharedString, Styled, Window, rgb};
use gpui_component::{ActiveTheme, Icon, Theme, ThemeMode, ThemeRegistry};
use kartaro_core::Status;
use kartaro_core::config::ThemeChoice;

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
const RED: u32 = 0xeb5757;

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
        GitCompare
    ]
);

/// The assets of the app: the default icon bundle of gpui-component and `ExtraIcons`.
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

/// The font sizes at 100%. `FONT_SIZE` is `font.size` of `kartaro.json`.
const FONT_SIZE: f32 = 14.;
const MONO_FONT_SIZE: f32 = 13.;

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

/// Sets the zoom (G-98). The base font size scales the text and the components of gpui-component.
pub fn set_zoom(percent: u16, cx: &mut App) {
    ZOOM.store(percent, Ordering::Relaxed);
    let theme = Theme::global_mut(cx);
    // Each change of the theme reads the sizes from these configs, thus the zoom stays.
    for config in [&mut theme.light_theme, &mut theme.dark_theme] {
        let config = Rc::make_mut(config);
        config.font_size = Some(FONT_SIZE * zoom());
        config.mono_font_size = Some(MONO_FONT_SIZE * zoom());
    }
    let mode = theme.mode;
    Theme::change(mode, None, cx);
    cx.refresh_windows();
}

/// Applies a theme choice. `System` follows the appearance of the window.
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
/// The color of a tag in place of `NAME_RED`.
const TAG_CYAN: u32 = 0x0891b2;

/// The eight colors of names. They read on the light and the dark theme (G-32).
const NAME_COLORS: [u32; 8] = [0x3b82f6, 0x8b5cf6, 0xec4899, NAME_RED, 0xf97316, 0xd97706, 0x22c55e, 0x14b8a6];

/// A fixed color for a name. The same name always gives the same color.
fn name_color(name: &str) -> Hsla {
    let mut hash: u32 = 0;
    for byte in name.bytes() {
        hash = u32::from(byte).wrapping_add(hash << 6).wrapping_add(hash << 16).wrapping_sub(hash);
    }
    hex(NAME_COLORS[hash as usize % NAME_COLORS.len()])
}

/// A fixed color for an agent name (G-32).
pub fn agent_color(name: &str) -> Hsla {
    name_color(name)
}

/// A fixed color for a tag (G-78). No tag is red, because red is the color of P0 (G-122).
pub fn tag_color(tag: &str) -> Hsla {
    let color = name_color(tag);
    if color == hex(NAME_RED) { hex(TAG_CYAN) } else { color }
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
        Status::Review => hex(ACCENT),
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
        assert_eq!(tag_color("bug"), agent_color("bug"));
    }

    #[test]
    fn no_tag_is_red() {
        for tag in ["docs", "ux"] {
            assert_eq!(name_color(tag), hex(NAME_RED));
            assert_eq!(tag_color(tag), hex(TAG_CYAN));
        }
    }

    #[test]
    fn agent_color_is_stable_and_distinct() {
        let names = ["pi", "codex", "claude", "gemini", "commandcode"];
        for name in names {
            assert_eq!(agent_color(name), agent_color(name));
        }
        for (i, a) in names.iter().enumerate() {
            for b in &names[i + 1..] {
                assert_ne!(agent_color(a), agent_color(b), "{a} and {b} have the same color");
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
