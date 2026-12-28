//! Where Docker listens. The sandbox hides these sockets (A-46).

use std::fs;
use std::path::{Path, PathBuf};

/// The sockets of the Docker contexts and of `DOCKER_HOST`: a program such as Colima or OrbStack has its own.
pub(super) fn docker_sockets(var: &impl Fn(&str) -> Option<PathBuf>, home: &Path) -> Vec<PathBuf> {
    let config = var("DOCKER_CONFIG").unwrap_or_else(|| home.join(".docker"));
    let host = |file: PathBuf| {
        let context: serde_json::Value = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
        Some(context["Endpoints"]["docker"]["Host"].as_str()?.to_string())
    };
    let contexts = fs::read_dir(config.join("contexts/meta")).into_iter().flatten();
    let contexts = contexts.filter_map(|entry| host(entry.ok()?.path().join("meta.json")));
    let variable = var("DOCKER_HOST").map(|value| value.to_string_lossy().into_owned());
    contexts.chain(variable).filter_map(|host| Some(PathBuf::from(host.strip_prefix("unix://")?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_sockets_of_the_contexts_and_of_the_variable() {
        let home = std::env::temp_dir().join(format!("kartaro-docker-{}", std::process::id()));
        // A context with a local socket, one with no local socket, and a file that is not JSON.
        for (name, text) in [
            ("a", r#"{"Endpoints":{"docker":{"Host":"unix:///run/a.sock"}}}"#),
            ("b", r#"{"Endpoints":{"docker":{"Host":"ssh://host"}}}"#),
            ("c", "no"),
        ] {
            let folder = home.join(".docker/contexts/meta").join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("meta.json"), text).unwrap();
        }
        let var = |name: &str| (name == "DOCKER_HOST").then(|| PathBuf::from("unix:///run/variable.sock"));
        let expected = ["/run/a.sock", "/run/variable.sock"].map(PathBuf::from);
        assert_eq!(docker_sockets(&var, &home), expected);
        fs::remove_dir_all(&home).unwrap();
    }
}
