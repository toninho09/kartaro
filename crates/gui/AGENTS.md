# GUI crate

The GPUI front-end. It renders the board, the themes and the dialogs of Kartaro.

## Rules

- The look follows Linear: dense, thin borders, small icons. The status and priority colors, the accent and the themes live in `theme.rs` and `themes/kartaro.json`; the user selects Light, Dark or System (G-09).
- Text on a colored base uses `theme::text_color(base, cx)`. A new base color for text needs a line in the `TEXT_COLORS` table in `theme.rs`; a test checks each pair. Icons, bars and tints keep the base color (G-129).
- Agent marks come from `theme::agent_mark(name)`. A card shows only the mark; the name goes in the tooltip (G-130).
- The accent color is only for interaction: selection, focus, unread dot, links and the main button. An element that is not for interaction does not use it (G-131).
