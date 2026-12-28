//! The colors of the code in a diff, with the grammars and the names of the code panel of the GUI.

use std::ops::Range;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

/// The names of `highlight.syntax` in `kartaro.json`. `theme.css` has a class with the color of each one.
pub(crate) const NAMES: [&str; 24] = [
    "keyword",
    "function",
    "constructor",
    "type",
    "string",
    "string.escape",
    "string.special",
    "string.regex",
    "number",
    "boolean",
    "constant",
    "comment",
    "comment.doc",
    "attribute",
    "property",
    "operator",
    "tag",
    "title",
    "text.literal",
    "text.code.span",
    "link_text",
    "link_uri",
    "emphasis",
    "emphasis.strong",
];

/// An agent writes the code, so a file can be made to keep the server busy. The time grows with the square of
/// the levels of the code, and the parser does not always look at its flag to stop: a hostile part of this size
/// takes 0.6 s. A line that is longer has no colors.
const PART_BYTES: usize = 32 * 1024;
/// After this time, the next parts have no colors.
const MAX_TIME: Duration = Duration::from_secs(1);

/// The parts of a line that have a color: the bytes and the index in `NAMES`.
pub(crate) type Spans = Vec<(Range<usize>, usize)>;

/// Runs `work` with a flag that stops the colors after `MAX_TIME`. One limit is for all the files of a page.
pub(crate) fn with_limit<T>(work: impl FnOnce(&AtomicUsize) -> T) -> T {
    let stop = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let clock = s.spawn(|| {
            // `unpark` comes when the work ends.
            std::thread::park_timeout(MAX_TIME);
            stop.store(1, Ordering::Relaxed);
        });
        let result = work(&stop);
        clock.thread().unpark();
        result
    })
}

/// The class of a name of `NAMES`.
pub(crate) fn class(name: &str) -> String {
    format!("s-{}", name.replace('.', "-"))
}

type Config = LazyLock<Option<HighlightConfiguration>>;

const GO_FUNCTIONS: &str = "
(call_expression function: (identifier) @function)
(call_expression function: (selector_expression field: (field_identifier) @function))
(function_declaration name: (identifier) @function)
(method_declaration name: (field_identifier) @function)";

/// The names of a language in a Markdown block and its file extensions, with its grammar.
static GRAMMARS: [(&[&str], Config); 9] = [
    (
        &["rs", "rust"],
        LazyLock::new(|| {
            use tree_sitter_rust::{HIGHLIGHTS_QUERY, INJECTIONS_QUERY, LANGUAGE};
            configured(HighlightConfiguration::new(LANGUAGE.into(), "rust", HIGHLIGHTS_QUERY, INJECTIONS_QUERY, ""))
        }),
    ),
    (
        &["ts", "mts", "cts", "typescript"],
        LazyLock::new(|| {
            let query = [tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY].join("\n");
            let language = tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into();
            configured(HighlightConfiguration::new(language, "typescript", &query, "", ""))
        }),
    ),
    (
        &["tsx"],
        LazyLock::new(|| {
            let query = [
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            ];
            let language = tree_sitter_typescript::LANGUAGE_TSX.into();
            configured(HighlightConfiguration::new(language, "tsx", &query.join("\n"), "", ""))
        }),
    ),
    (
        &["js", "mjs", "cjs", "jsx", "javascript"],
        LazyLock::new(|| {
            use tree_sitter_javascript::{HIGHLIGHT_QUERY, JSX_HIGHLIGHT_QUERY, LANGUAGE};
            let query = [HIGHLIGHT_QUERY, JSX_HIGHLIGHT_QUERY].join("\n");
            configured(HighlightConfiguration::new(LANGUAGE.into(), "javascript", &query, "", ""))
        }),
    ),
    (
        &["py", "pyi", "python"],
        LazyLock::new(|| {
            use tree_sitter_python::{HIGHLIGHTS_QUERY, LANGUAGE};
            configured(HighlightConfiguration::new(LANGUAGE.into(), "python", HIGHLIGHTS_QUERY, "", ""))
        }),
    ),
    (
        &["go", "golang"],
        LazyLock::new(|| {
            use tree_sitter_go::{HIGHLIGHTS_QUERY, LANGUAGE};
            // The last pattern of a name wins, and this query has the one for all the names after the functions.
            let query = [HIGHLIGHTS_QUERY, GO_FUNCTIONS].join("\n");
            configured(HighlightConfiguration::new(LANGUAGE.into(), "go", &query, "", ""))
        }),
    ),
    (
        &["toml"],
        LazyLock::new(|| {
            use tree_sitter_toml_ng::{HIGHLIGHTS_QUERY, LANGUAGE};
            configured(HighlightConfiguration::new(LANGUAGE.into(), "toml", HIGHLIGHTS_QUERY, "", ""))
        }),
    ),
    (
        &["md", "markdown"],
        LazyLock::new(|| {
            use tree_sitter_md::{HIGHLIGHT_QUERY_BLOCK, INJECTION_QUERY_BLOCK, LANGUAGE};
            let (colors, parts) = (HIGHLIGHT_QUERY_BLOCK, INJECTION_QUERY_BLOCK);
            configured(HighlightConfiguration::new(LANGUAGE.into(), "markdown", colors, parts, ""))
        }),
    ),
    (
        &["markdown_inline"],
        LazyLock::new(|| {
            use tree_sitter_md::{HIGHLIGHT_QUERY_INLINE, INLINE_LANGUAGE};
            let language = INLINE_LANGUAGE.into();
            configured(HighlightConfiguration::new(language, "markdown_inline", HIGHLIGHT_QUERY_INLINE, "", ""))
        }),
    ),
];

/// A query that is not for the version of its grammar gives code with no colors. A test finds it.
fn configured<E>(config: Result<HighlightConfiguration, E>) -> Option<HighlightConfiguration> {
    let mut config = config.ok()?;
    config.configure(&NAMES);
    Some(config)
}

fn grammar(name: &str) -> Option<&'static HighlightConfiguration> {
    GRAMMARS.iter().find(|(names, _)| names.contains(&name))?.1.as_ref()
}

/// The colors of each line of the file `path`, until `stop` is not 0. The lines can come from different parts of
/// the file.
pub(crate) fn lines(path: &str, lines: &[&str], stop: &AtomicUsize) -> Vec<Spans> {
    let mut colors = vec![Spans::new(); lines.len()];
    let extension = path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    let Some(config) = grammar(&extension) else { return colors };
    let mut start = 0;
    while start < lines.len() && stop.load(Ordering::Relaxed) == 0 {
        let mut size = 0;
        let count = lines[start..].iter().take_while(|line| {
            size += line.len() + 1;
            size <= PART_BYTES
        });
        let end = start + count.count();
        color(config, &lines[start..end], stop, &mut colors[start..end]);
        // A line that is too long is a part with no colors.
        start = end.max(start + 1);
    }
    colors
}

// With the function itself, the compiler wants a `'static` text.
#[expect(clippy::redundant_closure)]
fn color(config: &HighlightConfiguration, lines: &[&str], stop: &AtomicUsize, colors: &mut [Spans]) {
    let (source, mut highlighter) = (lines.join("\n"), Highlighter::new());
    let Ok(events) = highlighter.highlight(config, source.as_bytes(), None, Some(stop), |name| grammar(name)) else {
        return;
    };
    // The names that are open: the last one gives the color.
    let mut open = Vec::new();
    let (mut row, mut row_start) = (0, 0);
    for event in events {
        match event {
            Ok(HighlightEvent::HighlightStart(name)) => open.push(name.0),
            Ok(HighlightEvent::HighlightEnd) => drop(open.pop()),
            Ok(HighlightEvent::Source { start: mut at, end }) => {
                while at < end {
                    let row_end = row_start + lines[row].len();
                    if at > row_end {
                        (row, row_start) = (row + 1, row_end + 1);
                        continue;
                    }
                    let part = at - row_start..end.min(row_end) - row_start;
                    if let Some(name) = open.last()
                        && !part.is_empty()
                        && lines[row].get(part.clone()).is_some()
                    {
                        colors[row].push((part, *name));
                    }
                    // The next byte is the line break.
                    at = end.min(row_end + 1);
                }
            }
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// The parts with a color, as `name:text`.
    fn shown(path: &str, text: &str) -> Vec<String> {
        let source: Vec<&str> = text.split('\n').collect();
        let colors = lines(path, &source, &AtomicUsize::new(0));
        let parts = source.iter().zip(&colors).flat_map(|(line, spans)| {
            spans.iter().map(|(part, name)| format!("{}:{}", NAMES[*name], &line[part.clone()]))
        });
        parts.collect()
    }

    #[test]
    fn each_language_has_its_colors() {
        for (path, text, want) in [
            ("a.rs", "/// Doc é\nfn main() { let x = \"a\"; }", ["keyword:fn", "function:main", "string:\"a\""]),
            ("a.ts", "// c\nconst x: string = \"a\";", ["comment:// c", "keyword:const", "string:\"a\""]),
            ("a.tsx", "const x = <div id=\"a\">b</div>;", ["keyword:const", "tag:div", "string:\"a\""]),
            ("a.jsx", "function f() { return <p>1</p>; }", ["keyword:function", "function:f", "tag:p"]),
            ("a.py", "def f():\n    return \"a\" # c", ["keyword:def", "function:f", "comment:# c"]),
            ("a.go", "func f() string { return \"a\" }", ["keyword:func", "function:f", "string:\"a\""]),
            ("Cargo.TOML", "a = \"b\"\n# c\nd = 1", ["string:\"b\"", "comment:# c", "number:1"]),
            (
                "a.md",
                "# Title\n\n```rust\nfn a() {}\n```\n\nA `code`",
                ["title:Title", "keyword:fn", "text.literal:```rust"],
            ),
        ] {
            let parts = shown(path, text);
            for part in want {
                assert!(parts.iter().any(|p| p.trim_end() == part), "{path}: no {part} in {parts:?}");
            }
        }
        // Each grammar accepts its queries.
        assert!(GRAMMARS.iter().all(|(_, config)| config.is_some()));
    }

    #[test]
    fn a_name_that_is_not_known_has_no_colors() {
        for path in ["a.xyz", "Makefile", "", "a."] {
            assert!(shown(path, "fn main() {}").is_empty(), "{path}");
        }
        let stop = AtomicUsize::new(0);
        assert!(lines("a.rs", &[], &stop).is_empty());
        assert_eq!(lines("a.rs", &["", "", ""], &stop), [vec![], vec![], vec![]]);
    }

    #[test]
    fn a_large_file_has_colors_after_its_first_part() {
        let long = "x".repeat(PART_BYTES);
        let mut source = vec!["fn a() { b(1); }"; PART_BYTES / 10];
        source[1] = &long;
        let colors = lines("a.rs", &source, &AtomicUsize::new(0));
        assert_eq!(colors.iter().filter(|spans| spans.is_empty()).count(), 1);
        assert_eq!((&colors[0], colors[1].len()), (&colors[source.len() - 1], 0));
    }

    #[test]
    fn a_hostile_file_does_not_keep_the_server_busy() {
        // Many parts, each one with many levels. The time is for a build with no optimization.
        for (path, text) in [("a.go", "("), ("a.md", "*_")] {
            let line = text.repeat((PART_BYTES - 1) / text.len());
            let start = Instant::now();
            assert_eq!(with_limit(|stop| lines(path, &[line.as_str(); 60], stop)).len(), 60);
            let time = start.elapsed();
            assert!(time < 10 * MAX_TIME, "{path} {text}: {time:?}");
        }
        assert_eq!(lines("a.rs", &["fn a() {}"], &AtomicUsize::new(1)), [vec![]]);
    }
}
