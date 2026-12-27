//! The filter text: its terms and the prefix at the caret.

/// The prefixes of the filter that have suggestions.
pub const SUGGESTION_PREFIXES: [&str; 11] =
    ["tag", "owner", "member", "project", "status", "priority", "is", "has", "no", "run", "sort"];

/// Adds `term` to the filter text, or removes it when it is already a term (G-33).
pub fn toggle_filter_term(filter: &str, term: &str) -> String {
    let mut terms = kartaro_core::filter::groups(filter);
    if terms.iter().any(|t| t == term) {
        terms.retain(|t| t != term);
    } else {
        terms.push(term.to_string());
    }
    terms.join(" ")
}

/// The prefix and the typed text when the caret is right after `prefix:` (G-35).
pub fn suggestion_prefix(text: &str, caret: usize) -> Option<(String, String)> {
    let before = text.get(..caret)?;
    let token = before.rsplit(char::is_whitespace).next().unwrap_or("");
    let (prefix, typed) = token.split_once(':')?;
    if !SUGGESTION_PREFIXES.contains(&prefix) {
        return None;
    }
    Some((prefix.to_string(), typed.to_string()))
}

/// The value as the term has it: a member name with a space has quotes.
pub fn term_value(prefix: &str, value: &str) -> String {
    if prefix == "member" { kartaro_core::filter::member_value(value) } else { value.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestion_prefix_at_the_caret() {
        assert_eq!(suggestion_prefix("tag:ap", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:x status:", 13), Some(("status".into(), String::new())));
        assert_eq!(suggestion_prefix("foo ba", 6), None);
        assert_eq!(suggestion_prefix("title:foo", 9), None);
        assert_eq!(suggestion_prefix("tag:ap status:todo", 6), Some(("tag".into(), "ap".into())));
        assert_eq!(suggestion_prefix("tag:ap status:todo", 8), None);
        assert_eq!(suggestion_prefix("", 0), None);
        assert_eq!(suggestion_prefix("tag:ap", 999), None);
        assert_eq!(suggestion_prefix("tag:ap", 2), None);
    }

    #[test]
    fn a_member_name_with_a_space_has_quotes() {
        assert_eq!(term_value("member", "Ana Maria"), r#""Ana Maria""#);
        assert_eq!(term_value("member", "Ana"), "Ana");
        assert_eq!(term_value("tag", "needs review"), "needs review");
        // The completed term is one term, and the parser reads it.
        let term = format!("member:{}", term_value("member", "Ana Maria"));
        assert_eq!(kartaro_core::filter::terms(&format!("{term} ")), [term]);
        assert_eq!(suggestion_prefix(r#"member:"An"#, 10), Some(("member".into(), r#""An"#.into())));
    }

    #[test]
    fn toggles_filter_terms() {
        assert_eq!(toggle_filter_term("", "tag:ui"), "tag:ui");
        assert_eq!(toggle_filter_term("status:todo", "tag:ui"), "status:todo tag:ui");
        assert_eq!(toggle_filter_term("tag:ui status:todo", "tag:ui"), "status:todo");
        assert_eq!(toggle_filter_term("status:todo tag:ui owner:me", "tag:ui"), "status:todo owner:me");
        assert_eq!(toggle_filter_term("  status:todo   priority:P1 ", "priority:P1"), "status:todo");
        assert_eq!(toggle_filter_term("tag:ui-extra", "tag:ui"), "tag:ui-extra tag:ui");
        // A term in an `OR` group stays, and the new term is a group of its own.
        assert_eq!(toggle_filter_term("tag:ui OR tag:x", "tag:ui"), "tag:ui OR tag:x tag:ui");
        assert_eq!(toggle_filter_term("tag:ui OR tag:x tag:ui", "tag:ui"), "tag:ui OR tag:x");
    }
}
