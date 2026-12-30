//! The drawing of the grid and its colors.
//! Doc: docs/gui/agents/workflow.md

use super::*;

/// The colors of the terminal for the current theme.
pub(super) struct Palette {
    ansi: [Hsla; 16],
    foreground: Hsla,
    background: Hsla,
    selection: Hsla,
    cursor: Hsla,
}

impl Palette {
    pub(super) fn new(cx: &App) -> Self {
        let t = cx.theme();
        let (black, white, bright_black, bright_white) = if t.is_dark() {
            (rgb(0x3a3d45), rgb(0xd0d1d6), rgb(0x6b6f76), rgb(0xffffff))
        } else {
            (rgb(0x1f2023), rgb(0xc8c8d0), rgb(0x6b6f76), rgb(0xf4f4f6))
        };
        let base = [black, t.red, t.green, t.yellow, t.blue, t.magenta, t.cyan, white];
        let mut ansi = [black; 16];
        ansi[..8].copy_from_slice(&base);
        ansi[8..].copy_from_slice(&base);
        ansi[8] = bright_black;
        ansi[15] = bright_white;
        Self { ansi, foreground: t.foreground, background: t.background, selection: t.selection, cursor: t.caret }
    }

    fn color(&self, color: Color, colors: &Colors) -> Hsla {
        match color {
            Color::Spec(c) => rgb_of(c),
            Color::Indexed(i) => colors[i as usize].map(rgb_of).unwrap_or_else(|| self.indexed(i)),
            Color::Named(n) => {
                if let Some(c) = colors[n as usize] {
                    return rgb_of(c);
                }
                match n {
                    NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => self.foreground,
                    NamedColor::Background => self.background,
                    NamedColor::DimForeground => self.foreground.opacity(0.7),
                    n if (n as usize) < 16 => self.ansi[n as usize],
                    // The dim colors follow `DimBlack` in the same order as the base colors.
                    n => self.ansi[(n as usize - NamedColor::DimBlack as usize) % 8].opacity(0.7),
                }
            }
        }
    }

    /// The color of an entry of the color table: 256 colors, then the text, the background and the cursor.
    pub(super) fn at(&self, index: usize, colors: &Colors) -> Rgb {
        let color = match index {
            0..=255 => self.color(Color::Indexed(index as u8), colors),
            i if i == NamedColor::Background as usize => self.color(Color::Named(NamedColor::Background), colors),
            i if i == NamedColor::Cursor as usize => colors[i].map_or(self.cursor, rgb_of),
            _ => self.color(Color::Named(NamedColor::Foreground), colors),
        };
        let c = color.to_rgb();
        let byte = |v: f32| (v * 255.).round() as u8;
        Rgb { r: byte(c.r), g: byte(c.g), b: byte(c.b) }
    }

    /// The 256-color palette: 16 theme colors, a 6×6×6 cube and 24 grays.
    fn indexed(&self, i: u8) -> Hsla {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v as u32 * 40 };
                rgb(level(i / 36) << 16 | level((i / 6) % 6) << 8 | level(i % 6))
            }
            _ => {
                let v = 8 + (i as u32 - 232) * 10;
                rgb(v << 16 | v << 8 | v)
            }
        }
    }
}

pub(super) fn rgb(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

fn rgb_of(c: Rgb) -> Hsla {
    rgb((c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32)
}

/// Draws the visible grid: the cell backgrounds, the selection, the text and the cursor.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_grid(
    term: &Term<Listener>,
    layout: Layout,
    palette: &Palette,
    font: &Font,
    focused: bool,
    marked: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let lines = term.screen_lines();
    let cols = term.columns();
    let cell = layout.cell;
    let mut rows: Vec<(String, Vec<TextRun>)> = vec![(String::new(), Vec::new()); lines];
    for indexed in content.display_iter {
        let row = (indexed.point.line.0 + offset) as usize;
        let col = indexed.point.column.0;
        let Some((text, runs)) = rows.get_mut(row) else { continue };
        let flags = indexed.cell.flags;
        let mut fg = palette.color(indexed.cell.fg, content.colors);
        let mut bg = palette.color(indexed.cell.bg, content.colors);
        let mut has_bg = indexed.cell.bg != Color::Named(NamedColor::Background);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
            has_bg = true;
        }
        if flags.contains(Flags::DIM) {
            fg = fg.opacity(0.7);
        }
        if flags.contains(Flags::HIDDEN) {
            fg = bg;
        }
        let selected = content.selection.is_some_and(|s| s.contains(indexed.point));
        if selected {
            bg = palette.selection;
            has_bg = true;
        }
        if has_bg {
            let origin = layout.origin + point(cell.width * col as f32, cell.height * row as f32);
            window.paint_quad(fill(Bounds::new(origin, cell), bg));
        }
        // A wide char uses two cells. The spacer cell gets a space, so the next chars stay
        // in their columns.
        let c = if flags.contains(Flags::WIDE_CHAR_SPACER) || indexed.cell.c == '\0' { ' ' } else { indexed.cell.c };
        let start = text.len();
        text.push(c);
        // The accents and the other marks that are in the cell of their character.
        text.extend(indexed.cell.zerowidth().into_iter().flatten());
        let font = Font {
            weight: if flags.contains(Flags::BOLD) { FontWeight::BOLD } else { FontWeight::NORMAL },
            style: if flags.contains(Flags::ITALIC) { FontStyle::Italic } else { FontStyle::Normal },
            ..font.clone()
        };
        let underline = flags.intersects(Flags::ALL_UNDERLINES).then(|| gpui::UnderlineStyle {
            thickness: px(1.),
            color: Some(fg),
            wavy: flags.contains(Flags::UNDERCURL),
        });
        let strikethrough =
            flags.contains(Flags::STRIKEOUT).then(|| gpui::StrikethroughStyle { thickness: px(1.), color: Some(fg) });
        match runs.last_mut() {
            Some(last)
                if last.color == fg
                    && last.font == font
                    && last.underline == underline
                    && last.strikethrough == strikethrough =>
            {
                last.len += text.len() - start
            }
            _ => runs.push(TextRun {
                len: text.len() - start,
                font,
                color: fg,
                background_color: None,
                underline,
                strikethrough,
            }),
        }
    }
    let font_size = layout.font_size;
    for (row, (text, runs)) in rows.into_iter().enumerate() {
        let trimmed = text.trim_end_matches(' ').len();
        if trimmed == 0 {
            continue;
        }
        let runs = trim_runs(runs, trimmed);
        let line =
            window.text_system().shape_line(text[..trimmed].to_string().into(), font_size, &runs, Some(cell.width));
        let origin = layout.origin + point(px(0.), cell.height * row as f32);
        let _ = line.paint(origin, cell.height, TextAlign::Left, None, window, cx);
    }
    // The cursor: a block when the view has the focus, else an outline.
    let cursor = content.cursor;
    let row = cursor.point.line.0 + offset;
    if cursor.shape != CursorShape::Hidden && row >= 0 && (row as usize) < lines && cursor.point.column.0 < cols {
        let origin = layout.origin + point(cell.width * cursor.point.column.0 as f32, cell.height * row as f32);
        let bounds = Bounds::new(origin, cell);
        if let Some(text) = marked {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: palette.foreground,
                background_color: None,
                underline: Some(gpui::UnderlineStyle { thickness: px(1.), color: Some(palette.cursor), wavy: false }),
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text.to_string().into(), font_size, &[run], Some(cell.width));
            window.paint_quad(fill(bounds, palette.background));
            let _ = line.paint(origin, cell.height, TextAlign::Left, None, window, cx);
        } else if focused && cursor.shape == CursorShape::Block {
            window.paint_quad(fill(bounds, palette.cursor.opacity(0.6)));
        } else if focused && cursor.shape == CursorShape::Beam {
            window.paint_quad(fill(Bounds::new(origin, size(px(2.), cell.height)), palette.cursor));
        } else if focused && cursor.shape == CursorShape::Underline {
            let y = origin + point(px(0.), cell.height - px(2.));
            window.paint_quad(fill(Bounds::new(y, size(cell.width, px(2.))), palette.cursor));
        } else {
            window.paint_quad(gpui::outline(bounds, palette.cursor, gpui::BorderStyle::Solid));
        }
    }
}

/// Cuts the runs at `len` bytes.
fn trim_runs(runs: Vec<TextRun>, len: usize) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut used = 0;
    for mut run in runs {
        if used >= len {
            break;
        }
        run.len = run.len.min(len - used);
        used += run.len;
        out.push(run);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_and_gray_colors() {
        let p =
            Palette { ansi: [rgb(0); 16], foreground: rgb(0), background: rgb(0), selection: rgb(0), cursor: rgb(0) };
        assert_eq!(p.indexed(16), rgb(0x000000));
        assert_eq!(p.indexed(231), rgb(0xffffff));
        assert_eq!(p.indexed(196), rgb(0xff0000));
        assert_eq!(p.indexed(232), rgb(0x080808));
        let p = Palette { background: rgb(0x102030), cursor: rgb(0xff0000), ..p };
        let at = |i: NamedColor| p.at(i as usize, &Colors::default());
        assert_eq!(at(NamedColor::Background), Rgb { r: 0x10, g: 0x20, b: 0x30 });
        assert_eq!(at(NamedColor::Cursor), Rgb { r: 0xff, g: 0, b: 0 });
    }
}
