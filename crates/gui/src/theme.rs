//! Kartaro Light and Kartaro Dark themes, status colors and icons.

use std::borrow::Cow;
use std::rc::Rc;

use std::sync::atomic::{AtomicU16, Ordering};

use gpui::{App, AssetSource, BoxShadow, Hsla, Pixels, Rgba, SharedString, Styled, Window, rgb};
use gpui_component::{ActiveTheme, Icon, Theme, ThemeMode, ThemeRegistry};
use kartaro_app::marks;
use kartaro_app::palette::{self, ORANGE, THEMES};
pub use kartaro_app::palette::{ACCENT, GREEN, VIOLET};
use kartaro_core::Status;
use kartaro_core::config::ThemeChoice;

const LIGHT: &str = "Kartaro Light";
const DARK: &str = "Kartaro Dark";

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
        Users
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

/// The base font size at 100% zoom. `FONT_SIZE` is `font.size` of `crates/app/themes/kartaro.json`.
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

/// The color of a text on a tint of `base`, or on a card. A base color that is not in the table does not change.
pub fn text_color(base: Hsla, cx: &App) -> Hsla {
    text_color_of(base, cx.theme().mode.is_dark())
}

fn text_color_of(base: Hsla, dark: bool) -> Hsla {
    let c = Rgba::from(base);
    let byte = |v: f32| (v * 255.).round() as u32;
    let key = byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b);
    palette::text_color(key, dark).map_or(base, hex)
}

/// The two letters and the color of an agent (G-130).
pub fn agent_mark(name: &str) -> (SharedString, Hsla) {
    let (letters, color) = palette::agent_mark(name);
    (letters.into(), hex(color))
}

/// A fixed color for a tag (G-78).
pub fn tag_color(tag: &str) -> Hsla {
    hex(palette::tag_color(tag))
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
    let muted = cx.theme().muted_foreground;
    match status {
        Status::Backlog | Status::Archived => muted.opacity(0.6),
        _ => palette::status_color(status).map_or(muted, hex),
    }
}

/// The icon with the name of a file of Lucide.
pub fn lucide(name: &str) -> Icon {
    Icon::default().path(format!("icons/{name}.svg"))
}

/// The icon of a status, in the color of the status (G-78).
pub fn status_icon(status: Status, cx: &App) -> Icon {
    lucide(marks::status_icon(status)).text_color(status_color(status, cx))
}

/// The icon of a mark of `kartaro_app::marks`. No color is the muted color.
pub fn mark_icon((name, color): (&str, Option<u32>), cx: &App) -> Icon {
    lucide(name).text_color(color.map_or(cx.theme().muted_foreground, hex))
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
    palette::priority_color(priority).map_or(cx.theme().muted_foreground, hex)
}

/// The color of the orange mark for questions to the human.
pub fn question_color() -> Hsla {
    hex(ORANGE)
}

/// The color of a project: its `color` when set, else the stable color of the key (G-62).
pub fn project_color_of(key: &str, color: &str) -> Hsla {
    hex(palette::project_color(key, color))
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
    fn labels_and_icons() {
        assert_eq!(label(ThemeChoice::Light), "Light");
        assert_eq!(label(ThemeChoice::Dark), "Dark");
        assert_eq!(label(ThemeChoice::System), "System");
        let names: std::collections::HashSet<_> = Status::ALL.iter().map(|s| marks::status_icon(*s)).collect();
        assert_eq!(names.len(), Status::ALL.len(), "each status has its icon");
        for name in names {
            let file = format!("icons/{name}.svg");
            assert!(matches!(Assets.load(&file), Ok(Some(_))), "{name} has no file");
        }
        assert!(project_icon("none").is_none());
        assert_eq!(question_color(), hex(ORANGE));
        assert_eq!(focus_glow(hex(ACCENT)).len(), 1);
    }
}
