//! The sandbox hides the data folder (M-43). In each reply to the agent, the path of an attachment becomes
//! the path of a copy that the agent can read. The paths are in the list of attachments and also in the
//! texts: the GUI writes them in a description or an answer.
//! Doc: docs/architecture/sandbox.md

use std::path::{Path, PathBuf};

use kartaro_core::Service;
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::Value;

const FILES: &str = "/files/";

/// The folder of the copies and its path in the sandbox.
#[derive(Clone)]
pub(crate) struct Copies {
    pub folder: PathBuf,
    pub shown: PathBuf,
}

impl Copies {
    /// Changes the text and the structured content of `reply` (M-29).
    pub fn apply(&self, svc: &Service, reply: &mut CallToolResult) {
        for block in &mut reply.content {
            if let ContentBlock::Text(text) = block {
                text.text = self.text(svc, &text.text);
            }
        }
        if let Some(data) = &mut reply.structured_content {
            self.value(svc, data);
        }
    }

    fn value(&self, svc: &Service, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.text(svc, text),
            Value::Array(list) => list.iter_mut().for_each(|v| self.value(svc, v)),
            Value::Object(map) => map.values_mut().for_each(|v| self.value(svc, v)),
            _ => {}
        }
    }

    /// Replaces each `<data>/files/<name>` of `text`, when `name` is an attachment of the project.
    fn text(&self, svc: &Service, text: &str) -> String {
        let Some(data) = svc.files_dir().parent().and_then(|d| d.canonicalize().ok()) else { return text.into() };
        let mut out = String::new();
        let mut done = 0;
        for (at, _) in text.match_indices(FILES) {
            let after = &text[at + FILES.len()..];
            let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c))).unwrap_or(after.len());
            // A point can end the sentence.
            let name = after[..end].trim_end_matches('.');
            let before = &text[done..at];
            // The first `/` from which the path is the data folder. The path can have spaces or a link.
            let start = before
                .match_indices('/')
                .map(|(i, _)| i)
                .find(|i| Path::new(&before[*i..]).canonicalize().is_ok_and(|p| p == data));
            let Some(start) = start else { continue };
            let Some(copy) = self.copy(svc, name) else { continue };
            out += &before[..start];
            out += &copy;
            done = at + FILES.len() + name.len();
        }
        out + &text[done..]
    }

    /// The path in the sandbox of a copy of the attachment `name`.
    fn copy(&self, svc: &Service, name: &str) -> Option<String> {
        if !svc.has_attachment(name).unwrap_or(false) {
            return None;
        }
        let copy = self.folder.join(name);
        // With no copy, the agent cannot open the file, but it gets the reply.
        let made = copy.exists() || std::fs::copy(svc.files_dir().join(name), &copy).is_ok();
        made.then(|| self.shown.join(name).to_string_lossy().into_owned())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use kartaro_core::{Actor, Answer, NewTask, Service};
    use rmcp::ServiceExt;
    use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
    use serde_json::{Value, json};

    use crate::KartaroMcp;

    #[tokio::test]
    async fn a_path_in_a_text_becomes_the_path_of_a_copy() {
        let root = std::env::temp_dir().join(format!("kartaro share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("copies")).unwrap();
        std::fs::write(root.join("shot.png"), "picture").unwrap();
        // The GUI can have the data folder through a link.
        std::os::unix::fs::symlink(&root, root.join("link")).unwrap();
        let db = root.join("kartaro.db");
        let mut svc = Service::open(&db).unwrap();
        let mut attach = |key: &str| {
            svc.create_project(key, key).unwrap();
            let task = NewTask { title: "a".into(), ..Default::default() };
            let id = svc.create_task(&Actor::Human, key, task).unwrap().reference;
            svc.add_attachment(&Actor::Human, &id, &root.join("shot.png")).unwrap().file
        };
        let (own, other) = (attach("api"), attach("web"));
        let linked = own.replace(root.to_str().unwrap(), root.join("link").to_str().unwrap());
        let text = format!("see ![a]({own}), {linked}. Not ![b]({other}) or /no/files/x");
        let change = kartaro_core::TaskUpdate { description: Some(text), ..Default::default() };
        svc.update_task(&Actor::Human, "api#1", change).unwrap();

        let server = KartaroMcp::new(db, root.clone()).unwrap().sandboxed(Some("api")).unwrap();
        let server = server.sharing(root.join("copies"), "/shown".into());
        let (a, b) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
        let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1"));
        let client = info.serve(b).await.unwrap();
        let call = async |tool: &str, args: Value| {
            let params = CallToolRequestParams::new(tool.to_string()).with_arguments(args.as_object().unwrap().clone());
            let result = client.call_tool(params).await.unwrap();
            let text: String = result.content.iter().filter_map(|c| c.as_text()).map(|t| t.text.clone()).collect();
            (text, result.structured_content.unwrap_or_default().to_string())
        };
        let name = std::path::Path::new(&own).file_name().unwrap().to_str().unwrap();
        let copy = format!("/shown/{name}");

        let (text, data) = call("next_task", json!({})).await;
        for reply in [text, data] {
            assert!(reply.contains(&format!("![a]({copy}), {copy}.")), "{reply}");
            assert!(reply.contains(&format!("![b]({other})")) && reply.contains("/no/files/x"), "{reply}");
            assert!(!reply.contains(&own) && !reply.contains(&linked), "{reply}");
        }
        assert_eq!(std::fs::read_to_string(root.join("copies").join(name)).unwrap(), "picture");
        std::fs::remove_file(root.join("copies").join(name)).unwrap();

        svc.ask_human("pi", "api#1", &[kartaro_core::Question { question: "Which?".into(), ..Default::default() }])
            .unwrap();
        svc.answer("api#1", &[Answer { selected: vec![], other: Some(format!("![a]({own})")) }]).unwrap();
        let (text, data) = call("wait_for_decision", json!({"id": "api#1"})).await;
        for reply in [text, data] {
            assert!(reply.contains(&copy) && !reply.contains(&own), "{reply}");
        }
        assert!(root.join("copies").join(name).exists());
        drop(client);
        let _ = std::fs::remove_dir_all(&root);
    }
}
