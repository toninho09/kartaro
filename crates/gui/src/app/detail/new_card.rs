//! The "New card" dialog.

use super::*;

impl KartaroApp {
    pub(in crate::app) fn render_new_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(n) = &self.new_card else { return div().into_any_element() };
        let status = status_menu(
            n.status,
            |this, s, cx| {
                if let Some(n) = &mut this.new_card {
                    n.status = s;
                }
                cx.notify();
            },
            cx,
        );
        let priority = priority_menu(
            n.priority,
            |this, p, cx| {
                if let Some(n) = &mut this.new_card {
                    n.priority = p;
                }
                cx.notify();
            },
            cx,
        );
        let human = Switch::new("new-human").checked(n.human).small().on_click(cx.listener(|this, v: &bool, _, cx| {
            if let Some(n) = &mut this.new_card {
                n.human = *v;
            }
            cx.notify();
        }));
        let error = n.error.clone();
        let properties = v_flex()
            .gap_1()
            .child(property(Lucide::CircleDashed, "Status", status, cx))
            .child(property(Lucide::Flag, "Priority", priority, cx))
            .child(property(Lucide::User, "Human only", human.into_any_element(), cx))
            .child(property(Lucide::Tag, "Tags", Input::new(&self.tags_input).small().into_any_element(), cx))
            .child(property(Lucide::Link, "Waits on", self.waits_field(&[], false, cx), cx));
        v_flex()
            .gap_4()
            .pb_2()
            .child(self.task_text(cx))
            .child(v_flex().gap_2().child(section_label("Properties", cx)).child(properties))
            .children(
                error.map(|e| div().text_sm().text_color(crate::theme::text_color(cx.theme().danger, cx)).child(e)),
            )
            .into_any_element()
    }

    pub(in crate::app) fn render_new_card_footer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return div().into_any_element();
        }
        h_flex()
            .w_full()
            .gap_2()
            .justify_end()
            .child(
                Button::new("card-cancel")
                    .label("Cancel")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
            )
            .child(
                Button::new("card-create")
                    .icon(IconName::Plus)
                    .label("Create card")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.create_card(window, cx))),
            )
            .into_any_element()
    }
}
