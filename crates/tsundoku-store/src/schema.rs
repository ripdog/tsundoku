//! Database schema and migrations.

use crate::error::StoreError;
use rusqlite::Connection;

/// Migrations, applied in order. Index + 1 is the schema version.
/// Never edit a released migration; append a new one.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE ops (
    device TEXT    NOT NULL,
    seq    INTEGER NOT NULL,
    hlc    TEXT    NOT NULL,
    body   TEXT    NOT NULL,
    PRIMARY KEY (device, seq)
) WITHOUT ROWID;
CREATE INDEX ops_by_hlc ON ops (hlc);

CREATE TABLE blobs (
    hash TEXT PRIMARY KEY,
    data BLOB NOT NULL
) WITHOUT ROWID;

CREATE TABLE novels (
    novel                TEXT PRIMARY KEY,
    site                 TEXT NOT NULL,
    source_id            TEXT NOT NULL,
    title                TEXT,
    title_hlc            TEXT,
    translated_title     TEXT,
    translated_title_hlc TEXT,
    source_url           TEXT,
    source_url_hlc       TEXT,
    oneshot              INTEGER,
    oneshot_hlc          TEXT
) WITHOUT ROWID;

CREATE TABLE source_revisions (
    novel      TEXT    NOT NULL,
    number     INTEGER NOT NULL,
    content    TEXT    NOT NULL,
    title      TEXT    NOT NULL,
    source_url TEXT,
    hlc        TEXT    NOT NULL,
    PRIMARY KEY (novel, number, content)
) WITHOUT ROWID;

CREATE TABLE translations (
    id                TEXT PRIMARY KEY,
    novel             TEXT    NOT NULL,
    number            INTEGER NOT NULL,
    source            TEXT    NOT NULL,
    title             TEXT    NOT NULL,
    content           TEXT    NOT NULL,
    alignment         TEXT    NOT NULL,
    model             TEXT    NOT NULL,
    prompt_hash       TEXT    NOT NULL,
    paragraph_markers INTEGER NOT NULL,
    device            TEXT    NOT NULL,
    hlc               TEXT    NOT NULL
) WITHOUT ROWID;
CREATE INDEX translations_by_chapter ON translations (novel, number);

CREATE TABLE preferred_translations (
    novel       TEXT    NOT NULL,
    number      INTEGER NOT NULL,
    translation TEXT    NOT NULL,
    hlc         TEXT    NOT NULL,
    PRIMARY KEY (novel, number)
) WITHOUT ROWID;

CREATE TABLE name_votes (
    novel    TEXT    NOT NULL,
    original TEXT    NOT NULL,
    english  TEXT    NOT NULL,
    device   TEXT    NOT NULL,
    part     TEXT    NOT NULL,
    count    INTEGER NOT NULL,
    PRIMARY KEY (novel, original, english, device)
) WITHOUT ROWID;

CREATE TABLE name_overrides (
    novel    TEXT NOT NULL,
    original TEXT NOT NULL,
    english  TEXT,
    part     TEXT NOT NULL,
    hlc      TEXT NOT NULL,
    PRIMARY KEY (novel, original)
) WITHOUT ROWID;

CREATE TABLE scout_coverage (
    novel  TEXT    NOT NULL,
    number INTEGER NOT NULL,
    PRIMARY KEY (novel, number)
) WITHOUT ROWID;

CREATE TABLE reading_positions (
    novel    TEXT PRIMARY KEY,
    position TEXT NOT NULL,
    hlc      TEXT NOT NULL
) WITHOUT ROWID;
"#,
    r#"
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    hlc   TEXT NOT NULL
) WITHOUT ROWID;
"#,
    r#"
CREATE TABLE scout_limits (
    novel        TEXT PRIMARY KEY,
    last_chapter INTEGER,
    hlc          TEXT NOT NULL
) WITHOUT ROWID;
"#,
    // Reading places per chapter. The log has every place recorded so far. Chapters
    // had no read marks: `Library::init` works those out when it finds the meta key.
    r#"
CREATE TABLE chapter_positions (
    novel    TEXT    NOT NULL,
    number   INTEGER NOT NULL,
    position TEXT    NOT NULL,
    hlc      TEXT    NOT NULL,
    PRIMARY KEY (novel, number)
) WITHOUT ROWID;

CREATE TABLE chapter_marks (
    novel  TEXT    NOT NULL,
    number INTEGER NOT NULL,
    read   INTEGER NOT NULL,
    hlc    TEXT    NOT NULL,
    PRIMARY KEY (novel, number)
) WITHOUT ROWID;

INSERT INTO chapter_positions (novel, number, position, hlc)
SELECT json_extract(body, '$.kind.novel.site') || ':' || json_extract(body, '$.kind.novel.source_id'),
       json_extract(body, '$.kind.position.number') AS number,
       json_extract(body, '$.kind.position'),
       max(hlc)
FROM ops WHERE json_extract(body, '$.kind.op') = 'reading_position'
GROUP BY 1, 2;

INSERT INTO meta (key, value)
SELECT 'guess_read_chapters', '1' WHERE EXISTS (SELECT 1 FROM reading_positions);
"#,
    // The trash, and novels deleted for good. `dead_blobs` are texts of deleted novels,
    // to drop once nothing else refers to them.
    r#"
CREATE TABLE trash (
    novel   TEXT PRIMARY KEY,
    trashed INTEGER NOT NULL,
    hlc     TEXT    NOT NULL
) WITHOUT ROWID;

CREATE TABLE purges (
    novel TEXT PRIMARY KEY,
    hlc   TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE dead_blobs (
    hash TEXT PRIMARY KEY
) WITHOUT ROWID;
"#,
];

/// Newest schema version this build understands.
pub(crate) const VERSION: u32 = MIGRATIONS.len() as u32;

/// Brings the database up to the current schema.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), StoreError> {
    let found: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if found > VERSION {
        return Err(StoreError::TooNew {
            found,
            supported: VERSION,
        });
    }
    for (index, migration) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        let transaction = connection.transaction()?;
        transaction.execute_batch(migration)?;
        transaction.pragma_update(None, "user_version", index as u32 + 1)?;
        transaction.commit()?;
    }
    Ok(())
}
