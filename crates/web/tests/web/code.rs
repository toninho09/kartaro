//! The code panel: the diff of a round, the line notes and the images.

use std::fmt::Write as _;

use super::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn changed_file(path: &str, patch: &str) -> (CodeFile, String) {
    let count = |sign: char| patch.lines().filter(|l| l.starts_with(sign)).count() as u32;
    let file = CodeFile {
        path: path.into(),
        old_path: None,
        added: count('+'),
        removed: count('-'),
        shown: true,
        image: None,
    };
    (file, format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{patch}"))
}

/// A new file with `lines` lines.
fn added_file(path: &str, lines: usize) -> (CodeFile, String) {
    let mut patch = format!("@@ -0,0 +1,{lines} @@\n");
    (1..=lines).for_each(|n| writeln!(patch, "+line {n}").unwrap());
    changed_file(path, &patch)
}

impl Bench {
    /// Sends a round with one commit for each file.
    fn round(&mut self, files: Vec<(CodeFile, String)>, images: Vec<CodeImage>, since: Option<&str>) {
        let commit = |(i, (_, patch)): (usize, &(CodeFile, String))| {
            let commit = CodeCommit {
                sha: format!("{i:040}"),
                subject: format!("Commit {i} {SCRIPT}"),
                author: "Ana".into(),
                committed_at: 0,
            };
            (commit, patch.clone())
        };
        let mut all: Vec<CodeFile> = files.iter().map(|(file, _)| file.clone()).collect();
        for image in &images {
            let file = CodeFile { path: image.path.clone(), shown: false, ..changed_file("", "").0 };
            all.push(file);
        }
        let snapshot = CodeSnapshot {
            branch: Some("feat".into()),
            base: Some("main".into()),
            commits: files.iter().enumerate().map(commit).collect(),
            patch: Some(files.iter().map(|(_, patch)| patch.as_str()).collect()),
            files: all,
            images,
            range: None,
            since: since.map(String::from),
        };
        let up = TaskUpdate { code: Some(CodeChange::Round(snapshot)), ..Default::default() };
        self.s.update_task(&Actor::Human, "api#1", up).unwrap();
    }
}

/// The values of a note for the lines `start` to `line` of the new side.
fn note<'a>(path: &'a str, start: &'a str, line: &'a str) -> Vec<(&'a str, &'a str)> {
    let lines = [("start_side", "new"), ("start", start), ("side", "new"), ("line", line)];
    [vec![("card", "api#1"), ("round", "1"), ("path", path), ("body", "Why?")], lines.to_vec()].concat()
}

const HOSTILE: &str = "@@ -1,3 +1,3 @@\n fn a() {}\n-// old\n+// <script>alert(1)</script>\n let last = 1;\n";

#[tokio::test]
async fn the_panel_shows_the_parts_of_a_round() {
    let mut b = Bench::login("code-parts").await;
    assert!(!b.get("/p/api/1").await.text.contains("data-diff"));
    b.round(vec![changed_file("src/a.rs", HOSTILE), added_file("b.txt", 2)], vec![], None);
    let page = b.get("/p/api/1").await.text;
    for text in ["Round 1 · human", "feat → main", "/2 viewed", "a.rs", "src/", "/code/api/1/1?part="] {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(!page.contains(SCRIPT) && page.contains("0000000 Commit 0 &lt;script&gt;"));
    assert!(page.contains("/p/api/1?round=1&amp;part=1") && !page.contains("Since round"), "{page}");

    let diff = b.get("/code/api/1/1").await;
    assert_eq!((diff.status, diff.text.matches("class=\"file-diff\"").count()), (StatusCode::OK, 2));
    assert!(!diff.text.contains("<script") && diff.text.contains("&lt;script&gt;alert(1)"), "{}", diff.text);
    let one = b.get("/code/api/1/1?part=1&split=true").await.text;
    assert!(one.contains("b.txt") && !one.contains("a.rs") && one.contains("<table class=\"split\""), "{one}");

    // The next round has the changes since this one. An unknown part shows all.
    let since = changed_file("b.txt", "@@ -1 +1 @@\n-line 1\n+LINE 1\n").1;
    b.round(vec![changed_file("src/a.rs", HOSTILE)], vec![], Some(&since));
    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("Since round 1") && page.contains("/code/api/1/2?part="), "{page}");
    let part = b.get("/code/api/1/2?part=since").await.text;
    assert!(part.contains("<mark>LINE</mark> 1") && !part.contains("a.rs"), "{part}");
    assert!(b.get("/code/api/1/2?part=9").await.text.contains("a.rs"));
    // The round of the address stays, and the link "Close" does not have it.
    let old = b.get("/p/api/1?round=1&part=1").await.text;
    assert!(old.contains("/code/api/1/1?part=1") && old.contains("Select All to add line notes"), "{old}");
    assert!(old.contains("href=\"/p/api\""), "{old}");
    for path in ["/code/api/1/7", "/code/api/9/1", "/code/none/1/1"] {
        assert_eq!(b.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_long_round_comes_in_parts() {
    let mut b = Bench::login("code-long").await;
    let names: Vec<String> = (0..4).map(|i| format!("f{i}.txt")).collect();
    b.round(names.iter().map(|name| added_file(name, 700)).collect(), vec![], None);
    let first = b.get("/code/api/1/1").await.text;
    assert_eq!(first.matches("class=\"file-diff\"").count(), 2);
    assert!(
        first.contains("data-more=\"/code/api/1/1?part=&amp;split=false&amp;from=2\""),
        "{}",
        &first[first.len() - 300..]
    );
    let next = b.get("/code/api/1/1?part=&split=false&from=2").await.text;
    assert!(next.contains("f2.txt") && next.contains("f3.txt") && !next.contains("data-more"));
    // An index after the last file gives no error.
    for from in ["4", "99", "18446744073709551615"] {
        let reply = b.get(&format!("/code/api/1/1?from={from}")).await;
        assert_eq!((reply.status, reply.text.contains("file-diff")), (StatusCode::OK, false), "{from}");
    }
}

#[tokio::test]
async fn a_line_note_has_the_lines_of_the_patch() {
    let mut b = Bench::login("code-notes").await;
    b.round(vec![changed_file("a.rs", HOSTILE), added_file("long.txt", 80)], vec![], None);
    b.done("/do/line-note", &note("a.rs", "1", "2")).await;
    let d = b.s.task_detail("api#1").unwrap();
    let saved = d.comment_list.last().unwrap();
    let at = saved.note.as_ref().unwrap();
    // The server reads the quote. The browser cannot give another text.
    assert_eq!((saved.body.as_str(), at.code.as_str()), ("Why?", "fn a() {}\n// <script>alert(1)</script>"));
    assert_eq!((at.path.as_str(), at.start, at.line, at.round), ("a.rs", 1, 2, 1));
    let page = b.get("/p/api/1").await.text;
    assert!(
        page.contains("1 open note") && page.contains("data-line=\"2\"") && !page.contains("<script>alert"),
        "{page}"
    );

    for (path, start, line) in [("a.rs", "2", "1"), ("a.rs", "1", "9"), ("none.rs", "1", "1"), ("a.rs", "0", "0")] {
        let error = b.refused("/do/line-note", &note(path, start, line)).await;
        assert_eq!(error, "The code does not have these lines.", "{path} {start} {line}");
    }
    let error = b.refused("/do/line-note", &note("long.txt", "1", "51")).await;
    assert_eq!(error, "Select at most 50 lines for one note.");
    b.done("/do/line-note", &note("long.txt", "1", "50")).await;
    let mut empty = note("a.rs", "1", "1");
    empty[3].1 = "  ";
    assert_eq!(b.refused("/do/line-note", &empty).await, "Enter a note.");

    let id = saved.id.to_string();
    b.done("/do/note-resolve", &[("card", "api#1"), ("id", &id), ("resolved", "true")]).await;
    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("resolved by you") && page.contains("Reopen") && page.contains("1 open note"), "{page}");
    b.done("/do/note-resolve", &[("card", "api#1"), ("id", &id), ("resolved", "false")]).await;
    assert!(b.get("/p/api/1").await.text.contains("2 open notes"));
}

#[tokio::test]
async fn an_image_of_a_round_runs_no_script() {
    let mut b = Bench::login("code-images").await;
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{SCRIPT}</svg>");
    let image = |path: &str, bytes: &[u8]| CodeImage { path: path.into(), bytes: bytes.into() };
    b.round(vec![added_file("a.txt", 1)], vec![image("img/logo.png", PNG), image("x.svg", svg.as_bytes())], None);
    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("src=\"/code/api/1/1/image/1\"") && page.contains("/layer/image?card=api%231"), "{page}");
    let png = b.get("/code/api/1/1/image/1").await;
    assert_eq!((png.status, png.header("content-type")), (StatusCode::OK, "image/png"));
    assert!(png.header("content-disposition").starts_with("inline"));
    // The browser shows an SVG only as an image of the page. Its own address downloads it.
    let reply = b.get("/code/api/1/1/image/2").await;
    assert_eq!(reply.header("content-type"), "image/svg+xml");
    assert!(reply.header("content-disposition").starts_with("attachment"));
    assert!(reply.header("content-security-policy").contains("default-src 'none'"));
    // A file with no image, and an index that the round does not have.
    for index in [0, 3] {
        assert_eq!(b.get(&format!("/code/api/1/1/image/{index}")).await.status, StatusCode::NOT_FOUND, "{index}");
        let path = format!("/layer/image?card=api%231&round=1&index={index}");
        assert_eq!(b.get(&path).await.status, StatusCode::NOT_FOUND, "{index}");
    }
    let large = b.get("/layer/image?card=api%231&round=1&index=1").await.text;
    assert!(large.contains("Back to the diff") && large.contains("img/logo.png"), "{large}");
}
