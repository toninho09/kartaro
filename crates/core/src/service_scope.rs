//! The limit of a connection to one project (M-42). The server of an agent in a sandbox uses it.
//!
//! The limit is in a temporary table of the connection. The functions that find a project, a card or a
//! plan read it, so a new method of `Service` that uses them has the limit too.
//! Doc: docs/business-rules/projects/services.md

use rusqlite::{Connection, OptionalExtension};

use super::*;

pub(super) const SCOPE_TABLE: &str = "CREATE TEMP TABLE scope (key TEXT NOT NULL)";

/// The project of the limit. `None`: the connection has no limit.
pub(super) fn scope(conn: &Connection) -> Result<Option<String>, Error> {
    Ok(conn.prepare_cached("SELECT key FROM temp.scope")?.query_row([], |r| r.get(0)).optional()?)
}

/// Refuses a project that is not the one of the limit. `None`: all the projects.
pub(super) fn check_scope(conn: &Connection, key: Option<&str>) -> Result<(), Error> {
    match scope(conn)? {
        Some(own) if key != Some(own.as_str()) => {
            Err(Error::Forbidden(format!("this agent can only use the project {own}")))
        }
        _ => Ok(()),
    }
}

impl Service {
    /// Limits this connection to the project `key`. Each read and write of another project fails.
    pub fn restrict(&mut self, key: &str) -> Result<(), Error> {
        let key = self.project(key)?.key;
        self.conn.execute("INSERT INTO temp.scope (key) VALUES (?1)", [key])?;
        Ok(())
    }

    /// `true` when this connection can use the card `reference`.
    pub fn can_use(&self, reference: &str) -> bool {
        scope(&self.conn).is_ok_and(|own| own.is_none() || self.task(reference).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limited_connection_finds_only_its_project() {
        let mut svc = Service::open_in_memory().unwrap();
        for key in ["api", "web"] {
            svc.create_project(key, key).unwrap();
            svc.create_task(&Actor::Human, key, NewTask { title: "Work".into(), ..Default::default() }).unwrap();
        }
        assert!(svc.can_use("web#1"));
        svc.restrict("API").unwrap();
        assert!(svc.can_use("api#1") && !svc.can_use("web#1"));
        assert_eq!(svc.list_projects().unwrap().len(), 1);
        assert_eq!(svc.resolve_project(Path::new("/")).unwrap().unwrap().key, "api");
        let error = svc.list_tasks(None, "", None).unwrap_err().to_string();
        assert!(error.contains("can only use the project api"), "{error}");
        assert!(svc.restrict("web").is_err());
    }
}
