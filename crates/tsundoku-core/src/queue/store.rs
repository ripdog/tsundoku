//! Where the queue is kept: a SQLite file on this device. Unfinished jobs are read
//! once, when the queue opens; finished ones stay in the file and are read as asked for.

use super::{FinishMark, FinishedPage, QueueEntry, QueueError, QueueId};
use crate::job::JobSpec;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Schema version this build reads and writes.
const VERSION: i64 = 1;

/// `finish` counts up as jobs finish, and is null until then.
const SCHEMA: &str = "
CREATE TABLE jobs (
    id     INTEGER PRIMARY KEY,
    finish INTEGER,
    url    TEXT NOT NULL,
    entry  TEXT NOT NULL
);
CREATE INDEX jobs_by_finish ON jobs (finish);
CREATE INDEX jobs_by_url ON jobs (url);
CREATE TABLE counters (
    only_row    INTEGER PRIMARY KEY CHECK (only_row = 1),
    next_id     INTEGER NOT NULL,
    last_finish INTEGER NOT NULL
);
INSERT INTO counters VALUES (1, 0, 0);
";

/// The contents of `queue.json`, which held the queue before this file did.
#[derive(Deserialize)]
struct Legacy {
    next_id: u64,
    entries: Vec<QueueEntry>,
}

/// The saved queue.
pub(super) struct QueueStore {
    connection: Connection,
    next_id: u64,
    last_finish: u64,
}

impl QueueStore {
    /// Opens the queue at `path`, or an empty one in memory. A new file takes over the
    /// jobs of a `queue.json` beside it.
    pub(super) fn open(path: Option<&Path>) -> Result<Self, QueueError> {
        let mut connection = match path {
            Some(path) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|source| QueueError::Load {
                        path: path.to_path_buf(),
                        source,
                    })?;
                }
                let connection = Connection::open(path)?;
                connection.pragma_update(None, "journal_mode", "WAL")?;
                connection.pragma_update(None, "synchronous", "NORMAL")?;
                connection
            }
            None => Connection::open_in_memory()?,
        };
        connection.busy_timeout(std::time::Duration::from_secs(5))?;

        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > VERSION {
            return Err(QueueError::TooNew);
        }
        if version == 0 {
            let legacy = path.map(|path| path.with_file_name("queue.json"));
            let imported = legacy.as_deref().map(read_legacy).transpose()?.flatten();
            let transaction = connection.transaction()?;
            transaction.execute_batch(SCHEMA)?;
            transaction.pragma_update(None, "user_version", VERSION)?;
            if let Some(imported) = &imported {
                write(&transaction, &imported.entries, imported.next_id, 0)?;
            }
            transaction.commit()?;
            if imported.is_some()
                && let Some(legacy) = legacy
            {
                // Harmless if it stays: only a new file looks at it.
                let _ = std::fs::remove_file(legacy);
            }
        }

        let (next_id, last_finish): (i64, i64) =
            connection.query_row("SELECT next_id, last_finish FROM counters", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(Self {
            connection,
            next_id: next_id as u64,
            last_finish: last_finish as u64,
        })
    }

    /// An id no job has had.
    pub(super) fn new_id(&mut self) -> QueueId {
        self.next_id += 1;
        QueueId(self.next_id)
    }

    /// The point after every job finished so far.
    pub(super) fn mark(&self) -> FinishMark {
        FinishMark(self.last_finish)
    }

    /// Saves `entries` as all the unfinished jobs there are, adding any that are
    /// finished to the finished ones.
    pub(super) fn save(&mut self, entries: &[QueueEntry]) -> Result<(), QueueError> {
        let transaction = self.connection.transaction()?;
        let last_finish = write(&transaction, entries, self.next_id, self.last_finish)?;
        transaction.commit()?;
        self.last_finish = last_finish;
        Ok(())
    }

    /// The unfinished jobs, in queue order.
    pub(super) fn unfinished(&self) -> Result<Vec<QueueEntry>, QueueError> {
        self.entries(
            "SELECT entry FROM jobs WHERE finish IS NULL ORDER BY id",
            [],
        )
    }

    /// The jobs finished after `mark`, in queue order.
    pub(super) fn finished_after(&self, mark: FinishMark) -> Result<Vec<QueueEntry>, QueueError> {
        self.entries(
            "SELECT entry FROM jobs WHERE finish > ?1 ORDER BY id",
            [mark.0 as i64],
        )
    }

    /// The last `limit` jobs finished up to `mark`, latest first.
    pub(super) fn finished(
        &self,
        mark: FinishMark,
        limit: usize,
    ) -> Result<FinishedPage, QueueError> {
        let total: i64 = self.connection.query_row(
            "SELECT count(*) FROM jobs WHERE finish <= ?1",
            [mark.0 as i64],
            |row| row.get(0),
        )?;
        let entries = self.entries(
            "SELECT entry FROM jobs WHERE finish <= ?1 ORDER BY finish DESC LIMIT ?2",
            [mark.0 as i64, i64::try_from(limit).unwrap_or(i64::MAX)],
        )?;
        Ok(FinishedPage {
            total: total as usize,
            entries,
        })
    }

    /// The finished job `id`.
    pub(super) fn finished_entry(&self, id: QueueId) -> Result<Option<QueueEntry>, QueueError> {
        let text: Option<String> = self
            .connection
            .query_row(
                "SELECT entry FROM jobs WHERE id = ?1 AND finish IS NOT NULL",
                [id.0 as i64],
                |row| row.get(0),
            )
            .optional()?;
        text.map(|text| parse(&text)).transpose()
    }

    /// The job with exactly this `spec` that finished last.
    pub(super) fn last_finished_with(
        &self,
        spec: &JobSpec,
    ) -> Result<Option<QueueEntry>, QueueError> {
        let mut statement = self.connection.prepare(
            "SELECT entry FROM jobs WHERE url = ?1 AND finish IS NOT NULL ORDER BY finish DESC",
        )?;
        let mut rows = statement.query([&spec.url])?;
        while let Some(row) = rows.next()? {
            let entry = parse(&row.get::<_, String>(0)?)?;
            if entry.spec == *spec {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    /// Forgets the finished job `id`.
    pub(super) fn remove_finished(&self, id: QueueId) -> Result<(), QueueError> {
        self.connection.execute(
            "DELETE FROM jobs WHERE id = ?1 AND finish IS NOT NULL",
            [id.0 as i64],
        )?;
        Ok(())
    }

    fn entries(
        &self,
        query: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<Vec<QueueEntry>, QueueError> {
        let mut statement = self.connection.prepare(query)?;
        let mut rows = statement.query(parameters)?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            entries.push(parse(&row.get::<_, String>(0)?)?);
        }
        Ok(entries)
    }
}

/// Replaces the unfinished jobs with `entries`; returns the last finish number given out.
fn write(
    transaction: &Transaction<'_>,
    entries: &[QueueEntry],
    next_id: u64,
    mut last_finish: u64,
) -> Result<u64, QueueError> {
    transaction.execute("DELETE FROM jobs WHERE finish IS NULL", [])?;
    // Replacing matters when a finished job is back in line: its old row goes.
    let mut insert = transaction
        .prepare("INSERT OR REPLACE INTO jobs (id, finish, url, entry) VALUES (?1, ?2, ?3, ?4)")?;
    for entry in entries {
        let finish = entry.state.is_finished().then(|| {
            last_finish += 1;
            last_finish as i64
        });
        insert.execute(params![
            entry.id.0 as i64,
            finish,
            entry.spec.url,
            serde_json::to_string(entry).map_err(QueueError::Entry)?
        ])?;
    }
    transaction.execute(
        "UPDATE counters SET next_id = ?1, last_finish = ?2",
        [next_id as i64, last_finish as i64],
    )?;
    Ok(last_finish)
}

fn parse(text: &str) -> Result<QueueEntry, QueueError> {
    serde_json::from_str(text).map_err(QueueError::Entry)
}

fn read_legacy(path: &Path) -> Result<Option<Legacy>, QueueError> {
    let path = || PathBuf::from(path);
    let text = match std::fs::read_to_string(path()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(QueueError::Load {
                path: path(),
                source,
            });
        }
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|source| QueueError::Parse {
            path: path(),
            source,
        })
}
