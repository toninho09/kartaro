//! The page Memory of a project (P-43).
//! Doc: docs/gui/settings/project.md

use gpui::{AnyElement, Context};
use gpui_component::Icon;
use gpui_kit_assets::IconName as Lucide;

use super::{hint, page, rows, settings_group};
use crate::app::KartaroApp;

impl KartaroApp {
    pub(super) fn render_memory_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (pending, mut notes) = self.memory_rows(cx);
        let mut groups = Vec::new();
        if !pending.is_empty() {
            let icon = Icon::new(Lucide::Bot);
            groups.push(settings_group(icon, "Suggestions of the agents", rows(pending, cx), cx));
        }
        let text = format!(
            "Each agent reads these notes with its first task. Write decisions and rules that the repository does \
             not say. Do not write passwords. {} in use.",
            self.memory_size()
        );
        notes.insert(0, hint(text, cx));
        notes.push(self.new_note_field(cx));
        groups.push(settings_group(Icon::new(Lucide::BookOpen), "Notes", rows(notes, cx), cx));
        page(groups)
    }
}
