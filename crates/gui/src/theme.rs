//! Kartaro Light and Kartaro Dark themes, status colors and icons.

use std::borrow::Cow;

use gpui::{App, AssetSource, Hsla, SharedString, Window, rgb};
use gpui_component::{ActiveTheme, Icon, Theme, ThemeMode, ThemeRegistry};
use kartaro_core::Status;
use kartaro_core::config::ThemeChoice;

const THEMES: &str = include_str!("../themes/kartaro.json");
const LIGHT: &str = "Kartaro Light";
const DARK: &str = "Kartaro Dark";

/// The accent color of both themes.
pub const ACCENT: u32 = 0x5e6ad2;
const AMBER: u32 = 0xf2c94c;
const ORANGE: u32 = 0xf2994a;
const GREEN: u32 = 0x4cb782;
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
        CornerUpLeft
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

/// The eight colors of agent names. They read on the light and the dark theme (G-32).
const AGENT_COLORS: [u32; 8] = [0x3b82f6, 0x8b5cf6, 0xec4899, 0xef4444, 0xf97316, 0xd97706, 0x22c55e, 0x14b8a6];

/// A fixed color for an agent name. The same name always gives the same color (G-32).
pub fn agent_color(name: &str) -> Hsla {
    let mut hash: u32 = 0;
    for byte in name.bytes() {
        hash = u32::from(byte).wrapping_add(hash << 6).wrapping_add(hash << 16).wrapping_sub(hash);
    }
    hex(AGENT_COLORS[hash as usize % AGENT_COLORS.len()])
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
        Status::Backlog | Status::Closed => cx.theme().muted_foreground.opacity(0.6),
        Status::Todo => cx.theme().muted_foreground,
        Status::Doing => hex(AMBER),
        Status::AwaitingHuman => hex(ORANGE),
        Status::Review => hex(ACCENT),
        Status::Done => hex(GREEN),
    }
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
}
