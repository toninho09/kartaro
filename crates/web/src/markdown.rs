//! The Markdown texts of the cards. Agents write them, so no part of a text becomes HTML by itself: this file
//! writes each element from the tree of the parser, and HTML in a text shows as text.

use std::collections::HashMap;

use kartaro_app::text::{Segment, safe_link, segments};
use kartaro_core::Attachment;
use markdown::mdast::{AlignKind, List, ListItem, Node, Table};
use markdown::{Constructs, ParseOptions, to_mdast};
use maud::{Html, html};

/// The parts that are deeper than this do not show. A text can have thousands of levels, and each one uses the stack.
const MAX_DEPTH: usize = 40;

/// A line with more marks of quotes and lists than this, or a longer row of `*`, shows as it is. The time of the
/// parser grows with the square of the levels: 16 KiB of `>` keep it busy for a second.
const MAX_MARKS: usize = 100;

/// Where the links of a text go.
pub(crate) struct Links<'a> {
    /// The address of a card, from its reference `api#1`.
    pub card: &'a dyn Fn(&str) -> String,
    /// The files of the card. A text has the local path of a file, which a browser cannot open.
    pub files: &'a [Attachment],
}

/// The address of an attachment.
pub(crate) fn file_address(a: &Attachment) -> String {
    format!("/files/{}", a.id)
}

/// `true` for an image that the page shows. An SVG can have a script, so the browser only downloads it.
pub(crate) fn is_image(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" | "image/bmp")
}

/// The text as HTML.
pub(crate) fn render(text: &str, links: &Links) -> Html {
    let constructs = Constructs { html_flow: false, html_text: false, ..Constructs::gfm() };
    let options = ParseOptions { constructs, ..ParseOptions::gfm() };
    let tree = if has_many_levels(text) { None } else { to_mdast(text, &options).ok() };
    let Some(tree) = tree else { return html! { div.markdown { p.plain { (text) } } } };
    let nodes = tree.children().map_or(&[][..], Vec::as_slice);
    let mut definitions = HashMap::new();
    define(nodes, 0, &mut definitions);
    let html = html! { div.markdown { (Writer { links, definitions }.nodes(nodes, Place::default())) } };
    take_apart(tree);
    html
}

/// `true` when a line starts with too many marks of quotes and lists, or has a long row of `*`, `_` or `~`.
fn has_many_levels(text: &str) -> bool {
    text.lines().any(|line| {
        let start = line.trim_start_matches(|c: char| c.is_ascii_digit() || " \t>-+*.)".contains(c));
        let marks = line[..line.len() - start.len()].chars().filter(|c| ">-+*.)".contains(*c)).count();
        let (mut row, mut last) = (0, ' ');
        let long = line.chars().any(|c| {
            row = if c == last { row + 1 } else { 1 };
            last = c;
            row > MAX_MARKS && matches!(c, '*' | '_' | '~')
        });
        marks > MAX_MARKS || long
    })
}

/// Drops a tree with no recursion. The usual drop uses the stack for each level, and a text can have thousands.
fn take_apart(tree: Node) {
    let mut rest = vec![tree];
    while let Some(mut node) = rest.pop() {
        if let Some(children) = node.children_mut() {
            rest.append(children);
        }
    }
}

/// Finds the addresses of the links `[text][name]`.
fn define<'a>(nodes: &'a [Node], depth: usize, found: &mut HashMap<&'a str, &'a str>) {
    if depth > MAX_DEPTH {
        return;
    }
    for node in nodes {
        if let Node::Definition(d) = node {
            // As in CommonMark, the first definition of a name is the correct one.
            found.entry(&d.identifier).or_insert(&d.url);
        } else if let Some(children) = node.children() {
            define(children, depth + 1, found);
        }
    }
}

/// Where a node is.
#[derive(Clone, Copy, Default)]
struct Place {
    depth: usize,
    /// A link cannot have a link in it.
    link: bool,
}

impl Place {
    fn deeper(self) -> Self {
        Self { depth: self.depth + 1, ..self }
    }
}

struct Writer<'a> {
    links: &'a Links<'a>,
    definitions: HashMap<&'a str, &'a str>,
}

impl Writer<'_> {
    fn nodes(&self, nodes: &[Node], at: Place) -> Html {
        if at.depth > MAX_DEPTH {
            return html! { "…" };
        }
        html! { @for node in nodes { (self.node(node, at.deeper())) } }
    }

    fn node(&self, node: &Node, at: Place) -> Html {
        let url = |identifier: &str| self.definitions.get(identifier).copied().unwrap_or_default();
        match node {
            Node::Paragraph(n) => html! { p { (self.nodes(&n.children, at)) } },
            Node::Heading(n) => {
                let inner = self.nodes(&n.children, at);
                html! {
                    @match n.depth {
                        1 => { h1 { (inner) } }
                        2 => { h2 { (inner) } }
                        3 => { h3 { (inner) } }
                        _ => { h4 { (inner) } }
                    }
                }
            }
            Node::Blockquote(n) => html! { blockquote { (self.nodes(&n.children, at)) } },
            Node::List(n) => self.list(n, at),
            Node::Code(n) => html! { pre { code { (n.value) } } },
            Node::InlineCode(n) => html! { code { (n.value) } },
            Node::Text(n) => self.text(&n.value, at),
            Node::Emphasis(n) => html! { em { (self.nodes(&n.children, at)) } },
            Node::Strong(n) => html! { strong { (self.nodes(&n.children, at)) } },
            Node::Delete(n) => html! { del { (self.nodes(&n.children, at)) } },
            Node::Break(_) => html! { br; },
            Node::ThematicBreak(_) => html! { hr; },
            Node::Link(n) => self.link(&n.url, &n.children, at),
            Node::LinkReference(n) => self.link(url(&n.identifier), &n.children, at),
            Node::Image(n) => self.image(&n.url, &n.alt, at),
            Node::ImageReference(n) => self.image(url(&n.identifier), &n.alt, at),
            Node::Table(n) => self.table(n, at),
            Node::FootnoteReference(n) => html! { sup { "[" (n.identifier) "]" } },
            Node::FootnoteDefinition(n) => {
                html! { div.footnote { sup { "[" (n.identifier) "]" } (self.nodes(&n.children, at)) } }
            }
            Node::Html(n) => html! { (n.value) },
            // The address of a definition is in its links. The options turn the other nodes off.
            _ => html! {},
        }
    }

    /// A text, with its references `api#1` as links.
    fn text(&self, text: &str, at: Place) -> Html {
        if at.link {
            return html! { (text) };
        }
        html! {
            @for part in segments(text) {
                @match part {
                    Segment::Text(text) => { (text) }
                    Segment::Reference(card) => { a.reference href=((self.links.card)(&card)) { (card) } }
                }
            }
        }
    }

    fn list(&self, list: &List, at: Place) -> Html {
        let items = html! {
            @for node in &list.children {
                @if let Node::ListItem(item) = node { (self.item(item, list.spread || item.spread, at.deeper())) }
            }
        };
        html! {
            @if list.ordered { ol start=[list.start.filter(|start| *start != 1)] { (items) } }
            @else { ul { (items) } }
        }
    }

    fn item(&self, item: &ListItem, spread: bool, at: Place) -> Html {
        html! {
            li class=[item.checked.map(|_| "task")] {
                @if let Some(checked) = item.checked { input type="checkbox" disabled checked[checked]; }
                @for child in &item.children {
                    @match child {
                        // The items of a list with no empty lines have no space between them.
                        Node::Paragraph(p) if !spread => { (self.nodes(&p.children, at)) }
                        child => { (self.nodes(std::slice::from_ref(child), at)) }
                    }
                }
            }
        }
    }

    fn table(&self, table: &Table, at: Place) -> Html {
        let side = |column: usize| match table.align.get(column) {
            Some(AlignKind::Right) => Some("right"),
            Some(AlignKind::Center) => Some("center"),
            _ => None,
        };
        html! {
            div.table {
                table {
                    @for (i, row) in table.children.iter().enumerate() {
                        tr {
                            @for (column, cell) in row.children().into_iter().flatten().enumerate() {
                                @let inner = self.nodes(cell.children().map_or(&[], Vec::as_slice), at.deeper());
                                @if i == 0 { th class=[side(column)] { (inner) } }
                                @else { td class=[side(column)] { (inner) } }
                            }
                        }
                    }
                }
            }
        }
    }

    fn file(&self, url: &str) -> Option<&Attachment> {
        self.links.files.iter().find(|a| a.file == url)
    }

    /// A link to the web, an email address or a file of the card. Each other link is only its text.
    fn link(&self, url: &str, children: &[Node], at: Place) -> Html {
        let inner = self.nodes(children, Place { link: true, ..at });
        if at.link {
            return inner;
        }
        html! {
            @if let Some(file) = self.file(url) { a href=(file_address(file)) target="_blank" { (inner) } }
            @else if safe_link(url) { a href=(url) target="_blank" rel="noopener noreferrer" { (inner) } }
            @else { (inner) }
        }
    }

    /// An image of the card. The page asks no other server for an image: the server learns who reads the card.
    fn image(&self, url: &str, alt: &str, at: Place) -> Html {
        let text = if alt.is_empty() { "image" } else { alt };
        match self.file(url) {
            Some(file) if is_image(&file.mime) => html! { img src=(file_address(file)) alt=(alt) loading="lazy"; },
            Some(file) if !at.link => html! { a href=(file_address(file)) target="_blank" { (text) } },
            None if !at.link && safe_link(url) => {
                html! { a href=(url) target="_blank" rel="noopener noreferrer" { (text) } }
            }
            _ => html! { (text) },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use kartaro_core::MAX_TEXT_BYTES;

    use super::*;

    fn attachment(id: i64, file: &str, mime: &str) -> Attachment {
        Attachment { id, file: file.into(), name: file.into(), mime: mime.into(), size: 1, created_at: 0 }
    }

    /// The HTML in the `div` of the text.
    fn show(text: &str) -> String {
        let files = [attachment(7, "/k/files/1.png", "image/png"), attachment(8, "/k/files/2.svg", "image/svg+xml")];
        let card = |card: &str| format!("/card/{}", card.replace('#', "/"));
        let html = render(text, &Links { card: &card, files: &files }).into_string();
        html.strip_prefix("<div class=\"markdown\">").unwrap().strip_suffix("</div>").unwrap().to_string()
    }

    #[test]
    fn shows_the_parts_of_a_text() {
        assert_eq!(show("# One\n\nTwo **three** *four* ~~five~~ `six`"), {
            "<h1>One</h1><p>Two <strong>three</strong> <em>four</em> <del>five</del> <code>six</code></p>"
        });
        assert_eq!(show("- a\n- [x] b"), {
            "<ul><li>a</li><li class=\"task\"><input type=\"checkbox\" disabled checked>b</li></ul>"
        });
        assert_eq!(show("3. a\n\n4. b"), "<ol start=\"3\"><li><p>a</p></li><li><p>b</p></li></ol>");
        assert_eq!(show("```rust\nlet a = 1 < 2;\n```"), "<pre><code>let a = 1 &lt; 2;</code></pre>");
        assert_eq!(show("> a\n\n---"), "<blockquote><p>a</p></blockquote><hr>");
        assert_eq!(show("| a | b |\n|---|--:|\n| 1 | 2 |"), {
            "<div class=\"table\"><table><tr><th>a</th><th class=\"right\">b</th></tr>\
             <tr><td>1</td><td class=\"right\">2</td></tr></table></div>"
        });
        assert_eq!(show("a[^1]\n\n[^1]: b"), {
            "<p>a<sup>[1]</sup></p><div class=\"footnote\"><sup>[1]</sup><p>b</p></div>"
        });
        assert_eq!(show(""), "");
    }

    #[test]
    fn a_reference_opens_its_card() {
        assert_eq!(show("See api#12, not #3."), {
            "<p>See <a class=\"reference\" href=\"/card/api/12\">api#12</a>, not #3.</p>"
        });
        assert_eq!(show("`api#12`"), "<p><code>api#12</code></p>");
        // A link has no other link in it.
        let link = show("[see api#12](https://a.b)");
        assert_eq!(link.matches("<a ").count(), 1, "{link}");
    }

    #[test]
    fn html_and_unsafe_links_are_only_text() {
        assert_eq!(show("<script>alert(1)</script>"), "<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>");
        assert!(!show("a <img src=x onerror=alert(1)> b\n\n<div>\n<b>c</b>\n</div>").contains("<img"));
        for link in ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "file:///etc/passwd", "/do/undo"]
        {
            assert_eq!(show(&format!("[a]({link})")), "<p>a</p>", "{link}");
            assert_eq!(show(&format!("[a][x]\n\n[x]: {link}")), "<p>a</p>", "{link}");
            assert_eq!(show(&format!("![a]({link})")), "<p>a</p>", "{link}");
        }
        let link = show("[a](https://a.b/?q=\"onclick=x)");
        assert!(!link.contains("\"onclick"), "{link}");
        assert!(
            show("[a](https://a.b)").contains("href=\"https://a.b\" target=\"_blank\" rel=\"noopener noreferrer\"")
        );
        assert!(show("[a][x]\n\n[x]: https://a.b").contains("href=\"https://a.b\""));
    }

    #[test]
    fn a_file_of_the_card_comes_from_the_server() {
        assert_eq!(show("![a](/k/files/1.png)"), "<p><img src=\"/files/7\" alt=\"a\" loading=\"lazy\"></p>");
        assert_eq!(show("[a](/k/files/1.png)"), "<p><a href=\"/files/7\" target=\"_blank\">a</a></p>");
        // An SVG can have a script.
        assert_eq!(show("![a](/k/files/2.svg)"), "<p><a href=\"/files/8\" target=\"_blank\">a</a></p>");
        // The page asks no other server.
        let image = show("![a](https://a.b/c.png)");
        assert!(!image.contains("<img") && image.contains("href=\"https://a.b/c.png\""), "{image}");
        assert_eq!(show("![a](/k/files/9.png)"), "<p>a</p>");
    }

    /// An agent can write any text. It must not stop the server or keep it busy.
    #[test]
    fn a_text_with_many_levels_shows() {
        let full = |part: &str| part.repeat(MAX_TEXT_BYTES / part.len());
        let nested = |open: &str, close: &str| {
            let n = MAX_TEXT_BYTES / (open.len() + close.len());
            format!("{}{}", open.repeat(n), close.repeat(n))
        };
        let levels = format!("{}a\n", "> ".repeat(MAX_MARKS));
        let steps: String = (0..120).map(|i| format!("{}- a\n", "  ".repeat(i))).collect();
        let texts = [
            full(">"),
            full("> - "),
            full("- "),
            full("1. "),
            full(&levels),
            full("["),
            full("!["),
            full("*a "),
            full("`"),
            full("|a"),
            nested("*", "*"),
            nested("**a ", " a**"),
            nested("~~a ", " a~~"),
            nested("[a ", "](b)"),
            steps,
        ];
        for text in texts {
            // The threads of the server have this stack.
            let thread = std::thread::Builder::new().stack_size(2 << 20);
            let start = Instant::now();
            thread.spawn(move || show(&text)).unwrap().join().unwrap();
            assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        }
    }

    #[test]
    fn only_a_text_with_too_many_levels_shows_as_it_is() {
        assert!(!has_many_levels(&"-".repeat(80)) && !has_many_levels(&"a - b * c > d ".repeat(200)));
        assert!(!has_many_levels("> - 1. a\n> > b") && !has_many_levels(&"=".repeat(500)));
        assert_eq!(show(&">".repeat(101)), format!("<p class=\"plain\">{}</p>", "&gt;".repeat(101)));
    }
}
