//! The names of the models of Cursor CLI (P-147). Its list puts the effort, `fast` and `thinking` in the name, for
//! example `claude-opus-5-thinking-high-fast`. ACP has the short name `claude-opus-5` and one option for each part.
//! Doc: docs/gui/settings/agents.md

pub(crate) const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The parts of one name.
#[derive(Debug, PartialEq)]
pub(crate) struct Name {
    /// The short name. The terminal and ACP accept it.
    pub model: String,
    /// Empty: the name has no effort.
    pub effort: String,
    pub fast: bool,
    /// `None`: a short name, so Cursor CLI decides.
    pub thinking: Option<bool>,
}

impl Name {
    pub fn parse(name: &str) -> Self {
        let text = name.replace("extra-high", "xhigh");
        let mut words: Vec<&str> = text.strip_prefix("cursor-").unwrap_or(&text).split('-').collect();
        let (mut effort, mut fast, mut thinking) = ("", false, false);
        while words.len() > 1 {
            match words[words.len() - 1] {
                "fast" => fast = true,
                "thinking" => thinking = true,
                word if effort.is_empty() && EFFORTS.contains(&word) => effort = word,
                _ => break,
            }
            words.pop();
        }
        // `claude-4.6-sonnet` is `claude-sonnet-4-6`.
        if let ["claude", version, family @ ..] = &words[..]
            && version.starts_with(|c: char| c.is_ascii_digit())
        {
            words = [&["claude"], family, &version.split('.').collect::<Vec<_>>()].concat();
        }
        let model = words.join("-");
        let thinking = (model != name).then_some(thinking);
        Self { effort: effort.into(), fast, thinking, model }
    }
}

/// The short names of the list, each one time.
pub(crate) fn short_names(list: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in list.iter().map(|n| Name::parse(n).model) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The name in the list for `name` with `effort`. The terminal accepts an effort only as a part of such a name.
pub(crate) fn with_effort<'a>(list: &'a [String], name: &str, effort: &str) -> Option<&'a str> {
    let wanted = Name::parse(name);
    let found = list.iter().map(|n| (n, Name::parse(n))).filter(|(_, n)| {
        n.model == wanted.model
            && n.fast == wanted.fast
            // A name without the effort has the effort `medium`.
            && (n.effort == effort || (n.effort.is_empty() && effort == "medium"))
            && wanted.thinking.is_none_or(|t| n.thinking.unwrap_or_default() == t)
    });
    // As in ACP, a model that can think does it when the human does not select it.
    found.max_by_key(|(_, n)| n.thinking).map(|(name, _)| name.as_str())
}

/// The efforts that the list has for the model `name`. `None`: the list does not have the model. A model
/// with one effort has no choice, so its result is empty.
pub(crate) fn efforts(list: &[String], name: &str) -> Option<Vec<String>> {
    let wanted = Name::parse(name);
    let names = list.iter().map(|n| Name::parse(n)).filter(|n| n.model == wanted.model && n.fast == wanted.fast);
    let names = names.filter(|n| wanted.thinking.is_none_or(|t| n.thinking.unwrap_or_default() == t));
    let found: Vec<String> = names.map(|n| if n.effort.is_empty() { "medium".into() } else { n.effort }).collect();
    let known: Vec<String> = EFFORTS.iter().filter(|e| found.iter().any(|f| f == *e)).map(|e| e.to_string()).collect();
    (!found.is_empty()).then(|| if known.len() > 1 { known } else { Vec::new() })
}

/// `gemini-helium-high` is the model `gemini-helium` with the effort `high`.
pub(crate) fn split_effort(name: &str) -> (&str, &str) {
    name.rsplit_once('-').filter(|(_, e)| EFFORTS.contains(e)).unwrap_or((name, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_the_model_the_effort_and_the_switches() {
        let check = |name: &str, model: &str, effort: &str, fast: bool, thinking: Option<bool>| {
            let parts = Name { model: model.into(), effort: effort.into(), fast, thinking };
            assert_eq!(Name::parse(name), parts, "{name}");
        };
        check("auto", "auto", "", false, None);
        check("deepseek-v41-flash-1017-none", "deepseek-v41-flash-1017", "none", false, Some(false));
        check("composer-2.5", "composer-2.5", "", false, None);
        check("composer-2.5-fast", "composer-2.5", "", true, Some(false));
        check("claude-opus-5-thinking-high-fast", "claude-opus-5", "high", true, Some(true));
        check("claude-4.6-sonnet-max-thinking", "claude-sonnet-4-6", "max", false, Some(true));
        check("cursor-grok-4.5-low", "grok-4.5", "low", false, Some(false));
        check("gpt-5.5-extra-high", "gpt-5.5", "xhigh", false, Some(false));
    }

    #[test]
    fn the_list_has_each_model_one_time_and_the_terminal_gets_the_full_name() {
        let list = [
            "auto",
            "gpt-5.3-codex",
            "gpt-5.3-codex-high",
            "gpt-5.3-codex-high-fast",
            "claude-4.6-sonnet-low",
            "claude-4.6-sonnet-low-thinking",
        ]
        .map(String::from);
        assert_eq!(short_names(&list), ["auto", "gpt-5.3-codex", "claude-sonnet-4-6"]);
        for (name, effort, full) in [
            ("gpt-5.3-codex", "high", Some("gpt-5.3-codex-high")),
            ("gpt-5.3-codex", "medium", Some("gpt-5.3-codex")),
            ("gpt-5.3-codex-fast", "high", Some("gpt-5.3-codex-high-fast")),
            ("claude-sonnet-4-6", "low", Some("claude-4.6-sonnet-low-thinking")),
            ("claude-4.6-sonnet-high", "low", Some("claude-4.6-sonnet-low")),
            ("gpt-5.3-codex", "max", None),
            ("auto", "high", None),
        ] {
            assert_eq!(with_effort(&list, name, effort), full, "{name} {effort}");
        }
    }

    #[test]
    fn the_efforts_are_the_ones_of_the_model() {
        let list =
            ["auto", "gpt-5.3-codex", "gpt-5.3-codex-high", "gpt-5.3-codex-low", "gpt-5.3-codex-high-fast", "one-high"];
        let list = list.map(String::from);
        assert_eq!(efforts(&list, "gpt-5.3-codex").unwrap(), ["low", "medium", "high"]);
        assert!(efforts(&list, "auto").unwrap().is_empty());
        assert!(efforts(&list, "one").unwrap().is_empty());
        assert_eq!(efforts(&list, "x"), None);
        assert_eq!(split_effort("gemini-helium-high"), ("gemini-helium", "high"));
        assert_eq!(split_effort("gemini-helium"), ("gemini-helium", ""));
    }
}
