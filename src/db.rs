//! Local cache so opening a channel shows history immediately instead of waiting on a
//! REST round-trip.
//!
//! Only messages and users are cached. Servers, channels and members arrive complete in
//! every `Ready` frame, so persisting them would buy nothing — the cold-start cost this
//! is aimed at is message history, which `Ready` does *not* include.
//!
//! ponytail: rows are `(id, json)` rather than a column per field. At one homelab server's
//! volume the query surface is "give me this channel's last N", which needs no schema;
//! promote to real columns if search ever needs to run in sqlite instead of in the client.

use crate::models::{Message, User};
use rusqlite::Connection;

/// Per channel. Enough to fill a screen instantly; the live fetch replaces it anyway.
const KEEP_PER_CHANNEL: usize = 50;

pub struct Db(Connection);

impl Db {
    /// Returns `None` if the cache cannot be opened — the client works fine without it,
    /// so a broken cache must never be fatal.
    pub fn open() -> Option<Self> {
        let path = crate::config::Settings::path()?.with_file_name("cache.sqlite");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok()?;
        }
        Self::open_at(&path)
            .inspect_err(|e| eprintln!("cache: disabled ({e})"))
            .ok()
    }

    fn open_at(path: &std::path::Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS messages (
                 id      TEXT PRIMARY KEY,
                 channel TEXT NOT NULL,
                 json    TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS messages_by_channel ON messages (channel, id);
             CREATE TABLE IF NOT EXISTS users (
                 id   TEXT PRIMARY KEY,
                 json TEXT NOT NULL
             );",
        )?;
        Ok(Self(conn))
    }

    /// Replaces the cached window for a channel, keeping only the newest
    /// [`KEEP_PER_CHANNEL`]. Ids are ULIDs, so "newest" is just the tail.
    pub fn save_messages(&self, channel: &str, messages: &[Message]) {
        let start = messages.len().saturating_sub(KEEP_PER_CHANNEL);
        let result = (|| -> rusqlite::Result<()> {
            let tx = self.0.unchecked_transaction()?;
            tx.execute("DELETE FROM messages WHERE channel = ?1", [channel])?;
            {
                let mut stmt = tx.prepare(
                    "INSERT OR REPLACE INTO messages (id, channel, json) VALUES (?1, ?2, ?3)",
                )?;
                for msg in &messages[start..] {
                    let Ok(json) = serde_json::to_string(msg) else {
                        continue;
                    };
                    stmt.execute((&msg.id, channel, &json))?;
                }
            }
            tx.commit()
        })();
        if let Err(e) = result {
            eprintln!("cache: could not save {channel} ({e})");
        }
    }

    pub fn load_messages(&self, channel: &str) -> Vec<Message> {
        self.query(
            "SELECT json FROM messages WHERE channel = ?1 ORDER BY id",
            [channel],
        )
    }

    pub fn save_users(&self, users: impl Iterator<Item = User>) {
        let result = (|| -> rusqlite::Result<()> {
            let tx = self.0.unchecked_transaction()?;
            {
                let mut stmt =
                    tx.prepare("INSERT OR REPLACE INTO users (id, json) VALUES (?1, ?2)")?;
                for user in users {
                    let Ok(json) = serde_json::to_string(&user) else {
                        continue;
                    };
                    stmt.execute((&user.id, &json))?;
                }
            }
            tx.commit()
        })();
        if let Err(e) = result {
            eprintln!("cache: could not save users ({e})");
        }
    }

    pub fn load_users(&self) -> Vec<User> {
        self.query("SELECT json FROM users", [])
    }

    /// A row that no longer parses (a model changed shape between builds) is skipped
    /// rather than failing the load — a stale cache must not brick startup.
    fn query<T: serde::de::DeserializeOwned, P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Vec<T> {
        let Ok(mut stmt) = self.0.prepare(sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params, |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.filter_map(|r| r.ok())
            .filter_map(|json| serde_json::from_str(&json).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, channel: &str, content: &str) -> Message {
        serde_json::from_str(&format!(
            r#"{{"_id":"{id}","channel":"{channel}","author":"01U","content":"{content}"}}"#
        ))
        .unwrap()
    }

    fn temp_db() -> (Db, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_at(&dir.path().join("t.sqlite")).unwrap();
        (db, dir)
    }

    #[test]
    fn messages_round_trip_in_id_order() {
        let (db, _dir) = temp_db();
        db.save_messages(
            "01CH",
            &[
                message("01M1", "01CH", "one"),
                message("01M2", "01CH", "two"),
            ],
        );
        let got = db.load_messages("01CH");
        assert_eq!(
            got.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["01M1", "01M2"]
        );
        assert_eq!(got[1].content.as_deref(), Some("two"));
        // Another channel's cache is untouched and independent.
        assert!(db.load_messages("01OTHER").is_empty());
    }

    #[test]
    fn saving_replaces_rather_than_accumulates_and_caps_the_window() {
        let (db, _dir) = temp_db();
        let many: Vec<Message> = (0..KEEP_PER_CHANNEL + 20)
            .map(|i| message(&format!("01M{i:04}"), "01CH", "x"))
            .collect();
        db.save_messages("01CH", &many);
        let got = db.load_messages("01CH");
        assert_eq!(got.len(), KEEP_PER_CHANNEL, "window must be capped");
        // The newest are the ones kept.
        assert_eq!(got.last().unwrap().id, many.last().unwrap().id);

        // A later, smaller save must not leave the old rows behind.
        db.save_messages("01CH", &[message("01M9999", "01CH", "only")]);
        assert_eq!(db.load_messages("01CH").len(), 1);
    }

    #[test]
    fn a_row_that_no_longer_parses_is_skipped_not_fatal() {
        let (db, _dir) = temp_db();
        db.save_messages("01CH", &[message("01M1", "01CH", "fine")]);
        db.0.execute(
            "INSERT INTO messages (id, channel, json) VALUES ('01M2', '01CH', '{\"nope\":1}')",
            [],
        )
        .unwrap();
        let got = db.load_messages("01CH");
        assert_eq!(got.len(), 1, "the good row must still load");
        assert_eq!(got[0].id, "01M1");
    }
}
