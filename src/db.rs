mod import;
mod mysql;
mod postgres;
mod sqlite;
#[cfg(test)]
mod tests;

use std::{fmt::Write, time::Duration};

use crate::{
    import::Plan,
    model::{Engine, Output},
};
use anyhow::{Result, ensure};
pub use import::quote;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ROW_LIMIT: usize = 10_000;
const BYTE_LIMIT: usize = 8 * 1024 * 1024;

pub enum Session {
    Sqlite(rusqlite::Connection),
    MySql(::mysql::Conn),
    Postgres(Box<postgres::Session>),
}

impl Session {
    pub fn connect(engine: Engine, uri: &str) -> Result<Self> {
        ensure!(!uri.trim().is_empty(), "Enter a connection URI");
        Ok(match engine {
            Engine::Sqlite => Self::Sqlite(sqlite::connect(uri)?),
            Engine::MySql => Self::MySql(mysql::connect(uri)?),
            Engine::Postgres => Self::Postgres(Box::new(postgres::Session::connect(uri)?)),
        })
    }

    pub fn query(&mut self, sql: &str) -> Result<Output> {
        match self {
            Self::Sqlite(db) => sqlite::query(db, sql, false),
            Self::MySql(db) => mysql::query(db, sql),
            Self::Postgres(db) => db.query(sql),
        }
    }

    pub fn import(&mut self, plan: &Plan) -> Result<()> {
        plan.validate()?;
        match self {
            Self::Sqlite(db) => sqlite::import(db, plan),
            Self::MySql(db) => mysql::import(db, plan),
            Self::Postgres(db) => db.import(plan),
        }
    }

    pub fn query_read_only(&mut self, sql: &str) -> Result<Output> {
        let output = match self {
            Self::Sqlite(db) => sqlite::query(db, sql, true)?,
            Self::MySql(db) => mysql::query_read_only(db, sql)?,
            Self::Postgres(db) => db.query_read_only(sql)?,
        };
        ensure!(
            matches!(output, Output::Rows { .. }),
            "Expected a read-only query"
        );
        Ok(output)
    }

    pub fn schema(&mut self) -> Result<String> {
        let sql = match self {
            Self::Sqlite(_) => "SELECT sql || ';' FROM sqlite_master
                WHERE type IN ('table', 'view') AND sql IS NOT NULL ORDER BY name",
            Self::MySql(_) => "SELECT CONCAT(table_schema, '.', table_name, '.', column_name, ' ', data_type)
                FROM information_schema.columns WHERE table_schema = DATABASE()
                ORDER BY table_name, ordinal_position",
            Self::Postgres(_) => "SELECT table_schema || '.' || table_name || '.' || column_name || ' ' || data_type
                FROM information_schema.columns WHERE table_schema NOT IN ('pg_catalog', 'information_schema')
                ORDER BY table_schema, table_name, ordinal_position",
        };
        let Output::Rows {
            rows, truncated, ..
        } = self.query(sql)?
        else {
            anyhow::bail!("Missing schema result")
        };
        ensure!(!truncated, "Database schema is too large for Ask AI");
        if rows.is_empty() {
            return Ok("(database has no tables)".to_string());
        }
        Ok(rows.into_iter().flatten().collect::<Vec<_>>().join("\n"))
    }
}

struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    bytes: usize,
    truncated: bool,
}

impl Table {
    fn new(columns: Vec<String>) -> Self {
        Self {
            columns,
            rows: Vec::new(),
            bytes: 0,
            truncated: false,
        }
    }

    fn push(&mut self, cells: impl Iterator<Item = Result<String>>) -> Result<()> {
        if self.truncated || self.rows.len() == ROW_LIMIT {
            self.truncated = true;
            return Ok(());
        }
        let mut row = Vec::with_capacity(self.columns.len());
        for cell in cells {
            let cell = cell?;
            self.bytes += size_of::<String>() + cell.len();
            if self.bytes > BYTE_LIMIT {
                self.truncated = true;
                return Ok(());
            }
            row.push(cell);
        }
        self.rows.push(row);
        Ok(())
    }

    fn finish(self) -> Output {
        Output::Rows {
            columns: self.columns,
            rows: self.rows,
            truncated: self.truncated,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(2 + 2 * bytes.len());
    out.push_str("0x");
    for byte in bytes {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}
