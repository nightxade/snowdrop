//! The app's small records: settings, spaces, drafts, resume cursors. Their key names can carry an
//! account, so a row is found by the blinded name and the real one is sealed with the value.

use rusqlite::params;

use crate::seal::Blind;
use crate::{History, HistoryError};

impl History {
    /// Every record, by key; read once after unlock. A row that can't be read is removed, so that
    /// what is left behind by another key never passes for a setting.
    pub fn records(&mut self) -> Result<Vec<(String, String)>, HistoryError> {
        self.write(|ctx| {
            let mut statement = ctx.db.prepare("SELECT key, body FROM records")?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<(Blind, Vec<u8>)>>>()?;
            let mut out = Vec::with_capacity(rows.len());
            for (key, body) in rows {
                let record = ctx.keys.open_json("records", &[&key], &body);
                if let Some(record) = record {
                    out.push(record);
                } else {
                    ctx.skip();
                    ctx.db
                        .execute("DELETE FROM records WHERE key = ?1", [key])?;
                }
            }
            out.sort();
            Ok(out)
        })
    }

    pub fn put_record(&mut self, key: &str, value: &str) -> Result<(), HistoryError> {
        self.write(|ctx| {
            let id = ctx.keys.blind("record", key);
            let body = ctx.keys.seal_json("records", &[&id], &(key, value))?;
            ctx.db.execute(
                "INSERT OR REPLACE INTO records (key, body) VALUES (?1, ?2)",
                params![id, body],
            )?;
            Ok(())
        })
    }

    pub fn remove_record(&mut self, key: &str) -> Result<(), HistoryError> {
        self.write(|ctx| {
            let id = ctx.keys.blind("record", key);
            ctx.db.execute("DELETE FROM records WHERE key = ?1", [id])?;
            Ok(())
        })
    }
}
