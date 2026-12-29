use super::*;
use kartaro_core::{Answer, CommentKind, Question, QuestionOption, Status, Task};

fn task() -> Task {
    Task {
        id: 12,
        reference: "api#12".into(),
        project: "api".into(),
        project_id: 1,
        number: 12,
        title: "Fix login".into(),
        description: "Users see a timeout.".into(),
        status: Status::Doing,
        position: 1.,
        priority: Some(1),
        human: false,
        owner: Some("claude".into()),
        created_by: "human".into(),
        tags: vec!["auth".into(), "bug".into()],
        waits_on: vec!["api#3".into()],
        waits_on_plans: vec![14],
        plan: None,
        plan_review: false,
        parent: None,
        children: (0, 0),
        last_log: None,
        plan_change_hold: None,
        waiting: false,
        comments: 0,
        created_at: 0,
        updated_at: 0,
        status_at: 0,
        steps: Vec::new(),
        lease_at: None,
        code_stat: None,
        checked: false,
        check: None,
        agent: None,
        reviewers: None,
    }
}

fn comment(author: &str, body: &str, created_at: i64) -> Comment {
    Comment {
        id: 1,
        author: author.into(),
        author_kind: if author == "human" { "human".into() } else { "agent".into() },
        kind: CommentKind::Note,
        body: body.into(),
        questions: Vec::new(),
        answers: Vec::new(),
        created_at,
        edited_at: None,
        note: None,
        resolved: None,
        severity: None,
    }
}

#[test]
fn markdown_without_comments() {
    let detail = TaskDetail {
        task: task(),
        comment_list: Vec::new(),
        blocks: Vec::new(),
        changes: Vec::new(),
        rounds: Vec::new(),
        subtasks: Vec::new(),
        runs: Vec::new(),
        issue: None,
        request: None,
        plan: None,
        spent: Default::default(),
        total_spent: Default::default(),
        conversation: None,
        logs: Vec::new(),
        attachments: Vec::new(),
    };
    assert_eq!(
        task_markdown(&detail),
        "# Fix login\n\napi#12 · Doing · P1 · claude\nTags: auth, bug\nWaits on: api#3\nWaits on: plan #14\n\n## Description\n\nUsers see a timeout.\n"
    );
}

#[test]
fn markdown_skips_empty_fields() {
    let mut t = task();
    t.priority = None;
    t.owner = None;
    t.tags = Vec::new();
    t.waits_on = Vec::new();
    t.waits_on_plans.clear();
    t.description = "  ".into();
    let detail = TaskDetail {
        task: t,
        comment_list: Vec::new(),
        blocks: Vec::new(),
        changes: Vec::new(),
        rounds: Vec::new(),
        subtasks: Vec::new(),
        runs: Vec::new(),
        issue: None,
        request: None,
        plan: None,
        spent: Default::default(),
        total_spent: Default::default(),
        conversation: None,
        logs: Vec::new(),
        attachments: Vec::new(),
    };
    assert_eq!(task_markdown(&detail), "# Fix login\n\napi#12 · Doing\n");
}

#[test]
fn markdown_with_comments() {
    let detail = TaskDetail {
        task: task(),
        comment_list: vec![comment("claude", "Hello", 0), comment("human", "Hi", 3_661)],
        blocks: Vec::new(),
        changes: Vec::new(),
        rounds: Vec::new(),
        subtasks: Vec::new(),
        runs: Vec::new(),
        issue: None,
        request: None,
        plan: None,
        spent: Default::default(),
        total_spent: Default::default(),
        conversation: None,
        logs: Vec::new(),
        attachments: Vec::new(),
    };
    assert_eq!(
        task_markdown(&detail),
        "# Fix login\n\napi#12 · Doing · P1 · claude\nTags: auth, bug\nWaits on: api#3\nWaits on: plan #14\n\n## Description\n\nUsers see a timeout.\n\n## Comments\n\n- claude · 1970-01-01 00:00 UTC: Hello\n- human · 1970-01-01 01:01 UTC: Hi\n"
    );
}

#[test]
fn markdown_marks_the_answer_of_each_question() {
    let question = |id: i64, created_at: i64| Comment {
        id,
        kind: CommentKind::Question,
        body: String::new(),
        questions: vec![Question {
            header: "Auth".into(),
            question: "Which?".into(),
            options: ["a", "b"]
                .into_iter()
                .map(|label| QuestionOption { label: label.into(), description: String::new() })
                .collect(),
            multi_select: false,
        }],
        ..comment("pi", "", created_at)
    };
    let answer = Comment {
        id: 2,
        kind: CommentKind::Answer,
        body: String::new(),
        answers: vec![Answer { selected: vec!["a".into()], other: None }],
        ..comment("human", "", 60)
    };
    // The second question has no answer.
    let detail = TaskDetail {
        task: task(),
        comment_list: vec![question(1, 0), answer, question(3, 120)],
        blocks: Vec::new(),
        changes: Vec::new(),
        rounds: Vec::new(),
        subtasks: Vec::new(),
        runs: Vec::new(),
        issue: None,
        request: None,
        plan: None,
        spent: Default::default(),
        total_spent: Default::default(),
        conversation: None,
        logs: Vec::new(),
        attachments: Vec::new(),
    };
    assert_eq!(
        task_markdown(&detail),
        "# Fix login\n\napi#12 · Doing · P1 · claude\nTags: auth, bug\nWaits on: api#3\nWaits on: plan #14\n\n## Description\n\nUsers see a timeout.\n\n## Comments\n\n- pi · 1970-01-01 00:00 UTC: \n  - Auth: Which?\n    - [x] a\n    - [ ] b\n- human · 1970-01-01 00:01 UTC: Answer: a\n- pi · 1970-01-01 00:02 UTC: \n  - Auth: Which?\n    - [ ] a\n    - [ ] b\n"
    );
}

#[test]
fn markdown_with_steps_other_answer_and_work_log() {
    let mut t = task();
    t.steps = vec![
        kartaro_core::Step { text: "Read".into(), done: true },
        kartaro_core::Step { text: "Fix".into(), done: false },
    ];
    let question = Comment {
        id: 1,
        kind: CommentKind::Question,
        questions: vec![Question {
            header: String::new(),
            question: "Which?".into(),
            options: vec![QuestionOption { label: "a".into(), description: String::new() }],
            multi_select: false,
        }],
        ..comment("pi", "", 0)
    };
    let answer = Comment {
        id: 2,
        kind: CommentKind::Answer,
        answers: vec![Answer { selected: vec!["a".into()], other: Some("also b".into()) }],
        ..comment("human", "", 60)
    };
    let detail = TaskDetail {
        task: t,
        // An empty comment does not appear.
        comment_list: vec![question, answer, comment("claude", "  ", 90)],
        blocks: Vec::new(),
        changes: Vec::new(),
        rounds: Vec::new(),
        subtasks: Vec::new(),
        runs: Vec::new(),
        issue: None,
        request: None,
        plan: None,
        spent: Default::default(),
        total_spent: Default::default(),
        conversation: None,
        logs: vec![kartaro_core::WorkLogEntry {
            id: 1,
            author_kind: "agent".into(),
            author: "claude".into(),
            body: "ran tests".into(),
            created_at: 120,
        }],
        attachments: Vec::new(),
    };
    let md = task_markdown(&detail);
    assert!(md.contains("\n## Steps\n\n- [x] Read\n- [ ] Fix\n"), "{md}");
    assert!(md.contains("\n  - Which?\n    - [x] a\n    - Other: also b"), "{md}");
    assert!(md.contains("Answer: a; also b"), "{md}");
    assert!(!md.contains("claude · 1970-01-01 00:01"), "{md}");
    assert!(md.ends_with("\n## Work log\n\n- claude · 1970-01-01 00:02 UTC: ran tests\n"), "{md}");
}

#[test]
fn comment_text_shows_questions_and_answers() {
    let mut c = comment("pi", "Look", 0);
    c.questions = vec![Question {
        header: "Auth".into(),
        question: "Which?".into(),
        options: ["a", "b"]
            .into_iter()
            .map(|label| QuestionOption { label: label.into(), description: String::new() })
            .collect(),
        multi_select: false,
    }];
    assert_eq!(comment_text(&c), "Look\nAuth: Which?\n  • a\n  • b");
    let mut a = comment("human", "", 0);
    a.answers = vec![
        Answer { selected: vec!["a".into()], other: None },
        Answer { selected: Vec::new(), other: Some("free text".into()) },
    ];
    assert_eq!(comment_text(&a), "Answer: a\nAnswer: free text");
    let mut q = comment("pi", "", 0);
    q.questions =
        vec![Question { header: String::new(), question: "Ok?".into(), options: Vec::new(), multi_select: false }];
    assert_eq!(comment_text(&q), "Ok?");
}
