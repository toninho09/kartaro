//! The attachments of the tasks and their files.

use super::*;

/// Reads the file at `path` for an attachment (P-19). Returns the file name and the bytes.
/// Inserts the row of the file `file` that is already in the `files/` directory. The row holds
/// only the file name, so the data directory can move. The result has the file name in `file`.
/// Does not commit.
pub(super) fn insert_attachment_row(
    tx: &Transaction,
    actor: &Actor,
    task: &Task,
    file: &str,
    name: &str,
    mime: &str,
    size: i64,
) -> Result<Attachment, Error> {
    let ts = now();
    tx.execute(
        "INSERT INTO attachments (task_id, comment_id, file, name, mime, size, created_at)
         VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6)",
        params![task.id, file, name, mime, size, ts],
    )?;
    let id = tx.last_insert_rowid();
    // An attachment of the owner agent is a signal (rule 12).
    if let Actor::Agent(me) = actor
        && task.owner.as_deref() == Some(me.as_str())
    {
        tx.execute("UPDATE tasks SET lease_at = ?1 WHERE id = ?2", params![ts, task.id])?;
    }
    record(tx, "attachment.added", task.project_id, Some(task.id))?;
    Ok(Attachment { id, file: file.to_string(), name: name.to_string(), mime: mime.to_string(), size, created_at: ts })
}

/// Checks the size and the name of an attachment. Returns the trimmed name.
pub(super) fn check_attachment<'a>(name: &'a str, bytes: &[u8]) -> Result<&'a str, Error> {
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(Error::Invalid("attachment is larger than 10 MB".into()));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("attachment name cannot be empty".into()));
    }
    Ok(name)
}

/// Removes the files `names` of the `files/` directory. A file that is already gone is not an error.
pub(super) fn remove_files(files: &Path, names: impl IntoIterator<Item = impl AsRef<str>>) {
    for name in names {
        crate::journal::remove_file(&files.join(name.as_ref()));
    }
}

/// The file names of `files/` that the tasks of `sql` point to: the attachments and the copies of
/// the images of the code rounds (M-22). `sql` selects task ids and has one `i64` parameter.
pub(super) fn task_files(conn: &Connection, tasks: &str, id: i64) -> Result<Vec<String>, Error> {
    let mut names: Vec<String> = column(conn, &format!("SELECT file FROM attachments WHERE task_id IN ({tasks})"), id)?;
    let rounds: Vec<String> = column(conn, &format!("SELECT files FROM code_rounds WHERE task_id IN ({tasks})"), id)?;
    for json in rounds {
        for file in serde_json::from_str::<Vec<CodeFile>>(&json).unwrap_or_default() {
            names.extend(file.image);
        }
    }
    Ok(names)
}

/// The file names of `files/` that all the tasks point to, with the task.
pub(super) fn all_task_files(conn: &Connection) -> Result<Vec<(i64, String)>, Error> {
    let pairs = |sql: &str| -> Result<Vec<(i64, String)>, Error> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    let mut names = pairs("SELECT task_id, file FROM attachments")?;
    for (task, json) in pairs("SELECT task_id, files FROM code_rounds")? {
        // A name that Kartaro cannot read must not look like a free file.
        let files: Vec<CodeFile> = serde_json::from_str(&json)
            .map_err(|e| Error::Invalid(format!("a code round of the task {task} is damaged: {e}")))?;
        names.extend(files.into_iter().filter_map(|f| f.image).map(|name| (task, name)));
    }
    Ok(names)
}

/// A unique stored file name with the extension of `name`.
pub(super) fn unique_file_name(name: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let count = FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{nanos}-{count}.{ext}"),
        None => format!("{nanos}-{count}"),
    }
}

/// The MIME type from the file extension. Unknown types give `application/octet-stream`.
pub(crate) fn guess_mime(name: &str) -> String {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/ico",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

/// The attachments of the task, oldest first. `file` is the path in the `files/` directory.
pub(super) fn load_attachments(conn: &Connection, task_id: i64, files: &Path) -> Result<Vec<Attachment>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, file, name, mime, size, created_at FROM attachments WHERE task_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([task_id], |r| read_attachment_row(r, files))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// An attachment from the columns `id, file, name, mime, size, created_at`, with the full path of its file.
fn read_attachment_row(r: &rusqlite::Row, files: &Path) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: r.get(0)?,
        file: files.join(r.get::<_, String>(1)?).to_string_lossy().into_owned(),
        name: r.get(2)?,
        mime: r.get(3)?,
        size: r.get(4)?,
        created_at: r.get(5)?,
    })
}

impl Service {
    /// The `files/` directory of the attachments.
    pub fn files_dir(&self) -> &Path {
        &self.files
    }

    /// The attachment `id` of a task that this connection can see.
    pub fn attachment(&self, id: i64) -> Result<Attachment, Error> {
        let sql = "SELECT a.id, a.file, a.name, a.mime, a.size, a.created_at FROM attachments a
             JOIN tasks t ON t.id = a.task_id JOIN projects p ON p.id = t.project_id
             WHERE a.id = ?1 AND (?2 IS NULL OR p.key = ?2)";
        let row = self.conn.query_row(sql, params![id, scope(&self.conn)?], |r| read_attachment_row(r, &self.files));
        row.optional()?.ok_or_else(|| Error::NotFound(format!("no attachment {id}")))
    }

    /// `true` when `file` is an attachment of a task that this connection can see (M-42).
    pub fn has_attachment(&self, file: &str) -> Result<bool, Error> {
        let sql = "SELECT EXISTS (SELECT 1 FROM attachments a JOIN tasks t ON t.id = a.task_id
             JOIN projects p ON p.id = t.project_id WHERE a.file = ?1 AND (?2 IS NULL OR p.key = ?2))";
        Ok(self.conn.query_row(sql, params![file, scope(&self.conn)?], |r| r.get(0))?)
    }

    /// Attaches the file at `path` to the task (P-19). The file is copied to the `files/`
    /// directory. Any file type is accepted, up to 10 MB.
    /// Reads the file `path` for an attachment. Returns the display name and the bytes.
    /// Any file type is accepted, up to 10 MB. A caller that holds a lock reads the file before
    /// the lock, so the lock does not wait for the disk.
    pub fn read_attachment(path: &Path) -> Result<(String, Vec<u8>), Error> {
        let meta =
            std::fs::metadata(path).map_err(|e| Error::Invalid(format!("cannot read {}: {e}", path.display())))?;
        if !meta.is_file() {
            return Err(Error::Invalid(format!("{} is not a file", path.display())));
        }
        if meta.len() > MAX_ATTACHMENT_BYTES as u64 {
            return Err(Error::Invalid("attachment is larger than 10 MB".into()));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::Invalid(format!("bad file path {}", path.display())))?;
        let bytes = std::fs::read(path).map_err(|e| Error::Invalid(format!("cannot read {}: {e}", path.display())))?;
        Ok((name.to_string(), bytes))
    }

    pub fn add_attachment(&mut self, actor: &Actor, reference: &str, path: &Path) -> Result<Attachment, Error> {
        let (name, bytes) = Self::read_attachment(path)?;
        self.insert_attachment(actor, reference, &name, None, &bytes)
    }

    /// Attaches `bytes` with the display `name` to the task (P-19). The MIME type comes from
    /// `mime`, or from the file extension when `mime` is `None`.
    pub fn add_attachment_bytes(
        &mut self,
        actor: &Actor,
        reference: &str,
        name: &str,
        mime: Option<&str>,
        bytes: &[u8],
    ) -> Result<Attachment, Error> {
        self.insert_attachment(actor, reference, name, mime, bytes)
    }

    pub(super) fn insert_attachment(
        &mut self,
        actor: &Actor,
        reference: &str,
        name: &str,
        mime: Option<&str>,
        bytes: &[u8],
    ) -> Result<Attachment, Error> {
        actor.check()?;
        let name = check_attachment(name, bytes)?;
        let mime =
            mime.map(str::trim).filter(|m| !m.is_empty()).map(str::to_string).unwrap_or_else(|| guess_mime(name));
        // The file goes to disk before the transaction. The write lock does not wait for the disk.
        let file = self.write_file(name, bytes)?;
        let dir = self.files.clone();
        let result = (|| -> Result<Attachment, Error> {
            let tx = self.write()?;
            let task = find_task(&tx, reference)?;
            let mut attachment = insert_attachment_row(&tx, actor, &task, &file, name, &mime, bytes.len() as i64)?;
            // The caller gets the path, as `task_detail` gives it.
            attachment.file = dir.join(&attachment.file).to_string_lossy().into_owned();
            tx.commit()?;
            Ok(attachment)
        })();
        if result.is_err() {
            remove_files(&self.files, [&file]);
        }
        result
    }

    /// Writes `bytes` to the `files/` directory with a unique name. Returns the file name.
    pub(super) fn write_file(&self, name: &str, bytes: &[u8]) -> Result<String, Error> {
        std::fs::create_dir_all(&self.files)
            .map_err(|e| Error::Invalid(format!("cannot create {}: {e}", self.files.display())))?;
        let file = unique_file_name(name);
        let path = self.files.join(&file);
        std::fs::write(&path, bytes).map_err(|e| Error::Invalid(format!("cannot write {}: {e}", path.display())))?;
        Ok(file)
    }

    /// Removes the attachment `attachment_id` of `reference` and its file. Any actor can
    /// delete (P-19).
    pub fn delete_attachment(&mut self, reference: &str, attachment_id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let file: String = tx
            .query_row(
                "SELECT file FROM attachments WHERE id = ?1 AND task_id = ?2",
                params![attachment_id, task.id],
                |r| r.get(0),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    Error::NotFound(format!("no attachment {attachment_id} in {reference}"))
                }
                e => Error::Db(e),
            })?;
        tx.execute("DELETE FROM attachments WHERE id = ?1", params![attachment_id])?;
        record(&tx, "attachment.deleted", task.project_id, Some(task.id))?;
        tx.commit()?;
        remove_files(&self.files, [file]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_gives_the_mime_type() {
        for (names, mime) in [
            ("a.png", "image/png"),
            ("a.JPG a.jpeg", "image/jpeg"),
            ("a.gif", "image/gif"),
            ("a.webp", "image/webp"),
            ("a.svg", "image/svg+xml"),
            ("a.bmp", "image/bmp"),
            ("a.tif a.tiff", "image/tiff"),
            ("a.ico", "image/ico"),
            ("a.pdf", "application/pdf"),
            ("a.txt a.log", "text/plain"),
            ("a.md a.markdown", "text/markdown"),
            ("a.json", "application/json"),
            ("a.zip", "application/zip"),
            ("a.bin noext", "application/octet-stream"),
        ] {
            for name in names.split(' ') {
                assert_eq!(guess_mime(name), mime, "{name}");
            }
        }
    }
}
