//! The connections to the database. Each read has a connection of its own, so a slow page does not stop the
//! other pages. All the writes use one connection.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kartaro_core::{Error, Service};

/// The number of connections that stay open for the next reads.
const KEPT: usize = 4;

pub(crate) struct Pool {
    db: PathBuf,
    free: Mutex<Vec<Service>>,
    writer: Mutex<Service>,
}

impl Pool {
    pub(crate) fn new(db: PathBuf) -> Result<Self, Error> {
        let (first, writer) = (Service::open(&db)?, Service::open(&db)?);
        Ok(Self { db, free: Mutex::new(vec![first]), writer: Mutex::new(writer) })
    }

    pub(crate) fn db(&self) -> &Path {
        &self.db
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

    /// Runs `write` after the writes before it. It blocks the thread.
    pub(crate) fn write<T>(&self, write: impl FnOnce(&mut Service) -> T) -> T {
        write(&mut lock(&self.writer))
    }

    fn free(&self) -> MutexGuard<'_, Vec<Service>> {
        lock(&self.free)
    }
}

/// A panic of another request does not stop the server.
pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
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
        pool.write(|svc| svc.create_project("api", "API")).unwrap();
        assert_eq!(pool.read(|svc| svc.list_projects()).unwrap().len(), 1);
        // Windows does not delete a file that is open.
        drop(pool);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
