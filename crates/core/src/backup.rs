//! The daily copies of the database, the copies from before an update (A-34) and the restore of a copy (A-22).
//! The copies are in `backups/` next to the database. They do not contain `files/`.
//! Doc: docs/architecture/runtime.md

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, params};

use crate::{Error, civil_time, db, journal, now};

/// The number of daily copies that stay.
pub const KEEP: usize = 7;
/// The start of the name of a daily copy: `kartaro-YYYY-MM-DD.db`.
const DAILY: &str = "kartaro-";
/// The number of copies from before an update that stay.
pub const KEEP_UPDATES: usize = 3;
/// The start of the name of a copy from before an update: `before-update-YYYYMMDD-HHMMSS-v<version>.db`.
const UPDATE: &str = "before-update-";

/// The result of a restore.
#[derive(Debug, PartialEq, Eq)]
pub struct Restored {
    /// The copy of the database from before the restore. `None` when there was no database.
    pub before: Option<PathBuf>,
    /// The old database was damaged, so its file moved to `before` and a new file replaced it.
    pub damaged: bool,
}

/// The backup directory for the database at `db_path`.
pub fn dir(db_path: &Path) -> PathBuf {
    db_path.with_file_name("backups")
}

/// The names of the copies, oldest first: the daily copies, then the copies from before a restore
/// and from before an update.
pub fn list(db_path: &Path) -> Result<Vec<String>, Error> {
    let dir = dir(db_path);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_error("read", &dir, e)),
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok()?.strip_suffix(".db").map(str::to_string))
        .collect();
    names.sort_by_key(|name| (!name.starts_with(DAILY), name.clone()));
    Ok(names)
}

/// Makes the copy of today (UTC) when it does not exist, then removes the old daily copies.
/// Returns the path of a new copy. An error removes no old copy.
pub fn daily(db_path: &Path) -> Result<Option<PathBuf>, Error> {
    let (y, m, d, ..) = civil_time(now());
    let target = dir(db_path).join(format!("{DAILY}{y:04}-{m:02}-{d:02}.db"));
    if target.exists() {
        return Ok(None);
    }
    copy(db_path, &target)?;
    remove_old(db_path, DAILY, KEEP)?;
    journal::info("backup.daily", "", target.display());
    Ok(Some(target))
}

/// Copies the database before the migrations of an update. `version` is its schema version.
/// Then it removes the old copies of this type.
pub(crate) fn before_update(db_path: &Path, version: usize) -> Result<(), Error> {
    let (y, mo, d, h, mi, s) = civil_time(now());
    let target = dir(db_path).join(format!("{UPDATE}{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}-v{version}.db"));
    copy(db_path, &target)?;
    remove_old(db_path, UPDATE, KEEP_UPDATES)?;
    journal::info("backup.update", "", target.display());
    Ok(())
}

/// Keeps the last `keep` copies whose name starts with `prefix`.
fn remove_old(db_path: &Path, prefix: &str, keep: usize) -> Result<(), Error> {
    let names: Vec<String> = list(db_path)?.into_iter().filter(|name| name.starts_with(prefix)).collect();
    for name in &names[..names.len().saturating_sub(keep)] {
        journal::remove_file(&dir(db_path).join(format!("{name}.db")));
    }
    Ok(())
}

/// Puts the copy `name` (a name of `list`) in the database at `db_path`.
///
/// The open GUI and the MCP servers can stay open: SQLite writes the pages in one transaction.
/// The restored database has one event with a new `seq`, so each reader reads everything again.
// decisions (A-26)
pub fn restore(db_path: &Path, name: &str) -> Result<Restored, Error> {
    if !list(db_path)?.iter().any(|n| n == name) {
        return Err(Error::NotFound(format!("backup '{name}' not found; run `kartaro restore` to list the backups")));
    }
    // The work uses a second copy, so the backup file does not change.
    let work = dir(db_path).join(format!("restore-{}.tmp", std::process::id()));
    remove_database(&work);
    let result = restore_from(db_path, &dir(db_path).join(format!("{name}.db")), &work);
    remove_database(&work);
    result
}

fn restore_from(db_path: &Path, source: &Path, work: &Path) -> Result<Restored, Error> {
    std::fs::copy(source, work).map_err(|e| io_error("read", source, e))?;
    // An old copy gets the new migrations here.
    let copy_conn = db::open_work_copy(work)?;
    let check: String = copy_conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(Error::Invalid(format!("the backup is damaged: {check}")));
    }

    let (y, mo, d, h, mi, s) = civil_time(now());
    let name = format!("before-restore-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}");
    let mut before = dir(db_path).join(format!("{name}.db"));
    // The rename in `copy` replaces a file. Two restores in one second must not lose the first copy.
    let mut n = 2;
    while before.exists() || before.with_extension("damaged").exists() {
        before.set_file_name(format!("{name}-{n}.db"));
        n += 1;
    }
    let mut restored = Restored { before: None, damaged: false };
    let mut last_seq = 0;
    let mut last_ids = Vec::new();
    if db_path.exists() {
        let read = || Ok((read_last_seq(db_path)?, read_last_ids(db_path)?));
        match copy(db_path, &before).and_then(|()| read()) {
            Ok((seq, ids)) => (last_seq, last_ids) = (seq, ids),
            Err(e) if is_damaged(&e) => {
                before.set_extension("damaged");
                move_database(db_path, &before)?;
                restored.damaged = true;
            }
            Err(e) => return Err(e),
        }
        restored.before = Some(before);
    }

    // The gap is for the events that agents write between the read of `last_seq` and the restore.
    let seq = last_seq.max(read_last_seq(work)?) + 1_000;
    // An agent can work during the restore, and the files and the locks of a run have the ID of the run.
    // Thus each table keeps its last ID: no new row gets the ID of a row that the backup does not know.
    for (table, id) in last_ids {
        let changed =
            copy_conn.execute("UPDATE sqlite_sequence SET seq = MAX(seq, ?2) WHERE name = ?1", params![table, id])?;
        if changed == 0 {
            copy_conn.execute("INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)", params![table, id])?;
        }
    }
    copy_conn.execute("DELETE FROM events", [])?;
    copy_conn.execute(
        "INSERT INTO events (seq, kind, created_at) VALUES (?1, 'database.restored', ?2)",
        params![seq, now()],
    )?;

    let mut live = Connection::open(db_path)?;
    live.busy_timeout(Duration::from_secs(5))?;
    let backup = rusqlite::backup::Backup::new(&copy_conn, &mut live)?;
    // -1 copies all the pages in one step, thus in one transaction.
    let mut tries = 0;
    loop {
        match backup.step(-1)? {
            rusqlite::backup::StepResult::Done => break,
            _ if tries < 50 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => return Err(Error::Invalid("the database is busy; try again".into())),
        }
    }
    drop(backup);
    drop(live);
    // The open sets WAL again.
    db::open(db_path)?;
    Ok(restored)
}

/// Writes a consistent copy of the database to `target`. Other processes can write at the same time.
fn copy(db_path: &Path, target: &Path) -> Result<(), Error> {
    let dir = dir(db_path);
    std::fs::create_dir_all(&dir).map_err(|e| io_error("create", &dir, e))?;
    // A stopped process leaves no half copy with the final name.
    let tmp = target.with_extension(format!("{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let result = vacuum_into(db_path, &tmp).and_then(|()| {
        // Windows writes a file to the disk only with the permission to change it.
        std::fs::File::options()
            .write(true)
            .open(&tmp)
            .and_then(|file| file.sync_all())
            .and_then(|()| std::fs::rename(&tmp, target))
            .map_err(|e| io_error("write", target, e))
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn vacuum_into(db_path: &Path, target: &Path) -> Result<(), Error> {
    let target = target.to_str().ok_or_else(|| Error::Invalid("the backup path is not UTF-8".into()))?;
    open_existing(db_path)?.execute("VACUUM INTO ?1", [target])?;
    Ok(())
}

fn read_last_seq(db_path: &Path) -> Result<i64, Error> {
    Ok(open_existing(db_path)?.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0))?)
}

/// The last ID of each table that does not use an ID again.
fn read_last_ids(db_path: &Path) -> Result<Vec<(String, i64)>, Error> {
    let conn = open_existing(db_path)?;
    let mut stmt = conn.prepare("SELECT name, seq FROM sqlite_sequence")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Opens the database without a migration. It does not create a file.
fn open_existing(path: &Path) -> Result<Connection, Error> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

fn is_damaged(error: &Error) -> bool {
    matches!(error, Error::Db(e) if matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    ))
}

/// The database file and the two files that SQLite puts next to it.
fn with_side_files(path: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|suffix| {
        let mut name = OsString::from(path);
        name.push(suffix);
        PathBuf::from(name)
    })
}

fn move_database(from: &Path, to: &Path) -> Result<(), Error> {
    for (from, to) in with_side_files(from).iter().zip(with_side_files(to)) {
        if from.exists() {
            std::fs::rename(from, &to).map_err(|e| io_error("move", from, e))?;
        }
    }
    Ok(())
}

fn remove_database(path: &Path) {
    for file in with_side_files(path) {
        let _ = std::fs::remove_file(file);
    }
}

fn io_error(action: &str, path: &Path, e: std::io::Error) -> Error {
    Error::Invalid(format!("cannot {action} {}: {e}", path.display()))
}
