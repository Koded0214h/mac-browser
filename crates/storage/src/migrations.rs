//! Schema migrations, tracked with SQLite's `user_version` pragma.

use rusqlite::Connection;

/// Each entry upgrades the schema from version `index` to `index + 1`.
/// Append only, and never edit a migration that has already shipped.
const MIGRATIONS: &[&str] = &[
    // v1
    "CREATE TABLE history (
        url         TEXT PRIMARY KEY,
        title       TEXT,
        visit_count INTEGER NOT NULL DEFAULT 1,
        last_visit  INTEGER NOT NULL
    );
    CREATE INDEX history_last_visit ON history(last_visit DESC);

    CREATE TABLE bookmarks (
        id      INTEGER PRIMARY KEY,
        url     TEXT NOT NULL UNIQUE,
        title   TEXT NOT NULL,
        created INTEGER NOT NULL
    );

    CREATE TABLE kv (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );",
];

pub fn apply(conn: &mut Connection) -> rusqlite::Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current.max(0) as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn).unwrap();
        apply(&mut conn).unwrap();
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
    }
}
