//! The colors of the GUI as CSS: a variable for each color of `kartaro.json` and a class for each fixed color.
//! The policy of the page forbids `style=`, so an element gets its color from a class.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::sync::LazyLock;

use kartaro_app::palette;
use kartaro_core::PROJECT_COLORS;

use crate::highlight;

/// The file `theme.css`.
pub(crate) static CSS: LazyLock<String> = LazyLock::new(css);

/// The class of a color. `None` is the muted color of the theme.
pub(crate) fn class(color: Option<u32>) -> String {
    color.map_or("c-muted".into(), |color| format!("c-{color:06x}"))
}

/// The colors that have a class: `--c` is the color, `--ct` the color of a text on a tint of it.
fn colors() -> BTreeSet<u32> {
    let projects = PROJECT_COLORS.iter().filter_map(|color| palette::parse_hex(color));
    palette::base_colors().chain(projects).collect()
}

fn css() -> String {
    let file: serde_json::Value = serde_json::from_str(palette::THEMES).unwrap_or_default();
    let part = |dark: bool, pointer: &str| {
        let mode = if dark { "dark" } else { "light" };
        let mut themes = file["themes"].as_array().into_iter().flatten();
        themes.find(|t| t["mode"] == mode).and_then(|t| t.pointer(pointer)?.as_object())
    };
    let theme = |dark| part(dark, "/colors");
    let mut css = String::from(":root {\n");
    if let (Some(light), Some(dark)) = (theme(false), theme(true)) {
        for (key, on_light) in light {
            let name = key.trim_end_matches(".background").replace(['.', '_'], "-");
            let (on_light, on_dark) = (on_light.as_str().unwrap_or(""), dark[key].as_str().unwrap_or(""));
            let _ = writeln!(css, "  --{name}: light-dark({on_light}, {on_dark});");
        }
    }
    css += "}\n.c-muted { --c: var(--muted-foreground); --ct: var(--muted-foreground); }\n";
    css += ".c-danger { --c: var(--danger); --ct: var(--danger); }\n";
    for color in colors() {
        let text = |dark| palette::text_color(color, dark).unwrap_or(color);
        let _ = writeln!(
            css,
            ".c-{color:06x} {{ --c: #{color:06x}; --ct: light-dark(#{:06x}, #{:06x}); }}",
            text(false),
            text(true)
        );
    }
    let syntax = "/highlight/syntax";
    if let (Some(light), Some(dark)) = (part(false, syntax), part(true, syntax)) {
        for name in highlight::NAMES {
            let _ = write!(css, ".{} {{", highlight::class(name));
            if let (Some(on_light), Some(on_dark)) = (light[name]["color"].as_str(), dark[name]["color"].as_str()) {
                let _ = write!(css, " color: light-dark({on_light}, {on_dark});");
            }
            if let Some(style) = light[name]["font_style"].as_str() {
                let _ = write!(css, " font-style: {style};");
            }
            if let Some(weight) = light[name]["font_weight"].as_u64() {
                let _ = write!(css, " font-weight: {weight};");
            }
            css += " }\n";
        }
    }
    css
}

#[cfg(test)]
mod tests {
    use kartaro_core::Status;

    use super::*;

    #[test]
    fn each_color_of_the_theme_and_of_a_mark_is_in_the_file() {
        for text in ["--background: light-dark(#fbfbfc, #0d0e10);", "--sidebar-accent:", "--muted-foreground:"] {
            assert!(CSS.contains(text), "{text}");
        }
        assert!(!CSS.contains("(,") && !CSS.contains(", )"), "a theme has no value for a color");
        let names = ["claude", "aider", "docs", "ux", "api", "infra", "x", ""];
        let marks = names.iter().flat_map(|n| {
            [palette::agent_mark(n).1, palette::tag_color(n), palette::project_color(n, ""), palette::ACCENT]
        });
        let priorities = (0..4).filter_map(|p| palette::priority_color(Some(p)));
        for color in marks.chain(priorities).chain(Status::ALL.into_iter().filter_map(palette::status_color)) {
            assert!(CSS.contains(&format!(".{} {{", class(Some(color)))), "{color:06x}");
        }
        assert!(CSS.contains(&format!(".{} {{", class(None))));
        // The names of the code are the ones of the theme.
        let file: serde_json::Value = serde_json::from_str(palette::THEMES).unwrap();
        let names: BTreeSet<&str> =
            file["themes"][0]["highlight"]["syntax"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(names, highlight::NAMES.into_iter().collect());
        assert!(CSS.contains(".s-keyword { color: light-dark(#7c3aed, #c4a7ff); }"));
        assert!(CSS.contains(".s-emphasis-strong { font-weight: 700; }"));
    }
}
