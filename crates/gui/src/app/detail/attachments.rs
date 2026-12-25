//! The attachments of a card: paste, drop, and the list.

use super::*;

impl KartaroApp {
    /// Adds the files of `paths` as attachments and inserts their Markdown reference (P-19).
    pub(super) fn drop_attachments(
        &mut self,
        paths: &ExternalPaths,
        target: PasteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        let mut snippets = Vec::new();
        for path in paths.paths() {
            self.add_path_attachment(path, &reference, &mut snippets, cx);
        }
        if !snippets.is_empty() {
            self.insert_markdown(target, &snippets.join("\n"), window, cx);
        }
    }

    /// Adds the image or files of a clipboard item as attachments and inserts their Markdown (P-19).
    pub(super) fn paste_attachment(
        &mut self,
        item: &ClipboardItem,
        target: PasteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        let mut snippets = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let name = format!("image.{}", image.format.extension());
                    let mime = image.format.mime_type();
                    match self.try_write(cx, |svc| {
                        svc.add_attachment_bytes(&Actor::Human, &reference, &name, Some(mime), &image.bytes)
                    }) {
                        Ok(a) => snippets.push(attachment_markdown(&a)),
                        Err(e) => self.error(e.to_string(), cx),
                    }
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    for path in paths.paths() {
                        self.add_path_attachment(path, &reference, &mut snippets, cx);
                    }
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if !snippets.is_empty() {
            self.insert_markdown(target, &snippets.join("\n"), window, cx);
        }
    }

    fn add_path_attachment(
        &mut self,
        path: &std::path::Path,
        reference: &str,
        snippets: &mut Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if path.is_dir() {
            return;
        }
        match self.try_write(cx, |svc| svc.add_attachment(&Actor::Human, reference, path)) {
            Ok(a) => snippets.push(attachment_markdown(&a)),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Inserts a Markdown reference in the description or the reply box at the cursor.
    fn insert_markdown(&mut self, target: PasteTarget, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = match target {
            PasteTarget::Description => self.description.clone(),
            PasteTarget::Reply => self.reply.clone(),
        };
        input.update(cx, |state, cx| {
            let current = state.value();
            let insert =
                if current.is_empty() || current.ends_with('\n') { format!("{text}\n") } else { format!("\n{text}\n") };
            state.insert(insert, window, cx);
        });
    }

    /// The list of attached files with thumbnails and delete buttons (P-19).
    pub(super) fn attachments_section(&self, attachments: &[Attachment], cx: &mut Context<Self>) -> AnyElement {
        if attachments.is_empty() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let mut list = v_flex().gap_2();
        for a in attachments {
            let (id, name) = (a.id, a.name.clone());
            let thumb = if a.mime.starts_with("image/") {
                div()
                    .flex_none()
                    .size(px(72.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(img(std::path::PathBuf::from(&a.file)).size_full().object_fit(gpui::ObjectFit::Contain))
                    .into_any_element()
            } else {
                div()
                    .flex_none()
                    .size(px(72.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(gpui_kit_assets::IconName::FileText).small().text_color(theme.muted_foreground))
                    .into_any_element()
            };
            list = list.child(
                h_flex()
                    .id(("attachment", a.id as u64))
                    .gap_3()
                    .items_center()
                    .child(thumb)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).truncate().child(a.name.clone()))
                            .child(
                                div()
                                    .id(("attachment-path", a.id as u64))
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .tooltip(tooltip_text(a.file.clone()))
                                    .child(format!("{} · {}", size_text(a.size), a.file)),
                            ),
                    )
                    .child(
                        Button::new(("delete-attachment", a.id as u64))
                            .label("Delete")
                            .danger()
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let Some(reference) = this.detail.as_ref().map(|d| d.task.reference.clone()) else {
                                    return;
                                };
                                let heading = format!("Delete \u{201c}{name}\u{201d}?");
                                let run = move |this: &mut KartaroApp, _: &mut Window, cx: &mut Context<KartaroApp>| {
                                    this.write(cx, |svc| svc.delete_attachment(&reference, id));
                                };
                                this.ask_delete(heading, "You cannot undo this.", "Delete", run, window, cx);
                            })),
                    ),
            );
        }
        v_flex().gap_2().child(section_label("Attachments", cx)).child(list).into_any_element()
    }
}

/// The text field that receives the Markdown of a new attachment (P-19).
#[derive(Clone, Copy)]
pub(in crate::app) enum PasteTarget {
    Description,
    Reply,
}

/// `true` when the clipboard has an image or file paths.
pub(super) fn has_file_payload(item: &ClipboardItem) -> bool {
    item.entries().iter().any(|entry| match entry {
        ClipboardEntry::Image(_) => true,
        ClipboardEntry::ExternalPaths(paths) => !paths.paths().is_empty(),
        ClipboardEntry::String(_) => false,
    })
}

/// The Markdown reference of an attachment: an image or a link.
fn attachment_markdown(a: &Attachment) -> String {
    if a.mime.starts_with("image/") {
        format!("![{}]({})", a.name, a.file)
    } else {
        format!("[{}]({})", a.name, a.file)
    }
}
