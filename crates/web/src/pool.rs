//! The connections to the database. Each read has a connection of its own, so a slow page does not stop the
//! other pages.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use kartaro_core::{Error, Service};

/// The number of connections that stay open for the next reads.
const KEPT: usize = 4;

pub(crate) struct Pool {
    db: PathBuf,
    free: Mutex<Vec<Service>>,
}

impl Pool {
    pub(crate) fn new(db: PathBuf) -> Result<Self, Error> {
        let first = Service::open(&db)?;
        Ok(Self { db, free: Mutex::new(vec![first]) })
    }

    /// Runs `read` with a connection. It blocks the thread.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&Service) -> Result<T, Error>) -> Result<T, Error> {
        let kept = self.free().pop();
        let svc = match kept {
            Some(svc) => svc,
            None => Service::open(&self.db)?,
        };
        let result = read(&svc);
        let mut free = self.free();
        if free.len() < KEPT {
            free.push(svc);
        }
        result
    }

    fn free(&self) -> std::sync::MutexGuard<'_, Vec<Service>> {
        self.free.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_reads_work_at_the_same_time() {
        let dir = std::env::temp_dir().join(format!("kartaro-web-pool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pool = Pool::new(dir.join("kartaro.db")).unwrap();
        let both = pool.read(|_| pool.read(|svc| svc.list_projects())).unwrap();
        assert!(both.is_empty());
        assert_eq!(pool.free().len(), 2);
        assert!(pool.read(|svc| svc.project("none")).is_err());
        assert_eq!(pool.free().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
