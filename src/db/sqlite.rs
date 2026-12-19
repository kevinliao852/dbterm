use anyhow::{Context, Result, ensure};
use rusqlite::{Batch, Connection, fallible_iterator::FallibleIterator, types::ValueRef};

use super::{Output, Table, hex};

pub(super) fn connect(uri: &str) -> Result<Connection> {
    let db = Connection::open(uri)?;
    db.query_row("PRAGMA schema_version", [], |_| Ok(()))?;
    Ok(db)
}

pub(super) fn query(db: &Connection, sql: &str, read_only: bool) -> Result<Output> {
    ensure!(
        !read_only || db.is_autocommit(),
        "Finish the current transaction before running generated SQL"
    );
    let mut batch = Batch::new(db, sql);
    let mut output = None;
    while let Some(mut statement) = batch.next()? {
        if read_only {
            ensure!(
                statement.readonly() && statement.column_count() > 0 && batch.next()?.is_none(),
                "Expected one read-only query"
            );
        }
        if statement.column_count() == 0 {
            let before = db.total_changes();
            statement.execute([])?;
            let count = if db.total_changes() == before {
                0
            } else {
                db.changes()
            };
            output = Some(Output::Affected(count));
            continue;
        }
        let mut table = Table::new(
            statement
                .column_names()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        );
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            table.push((0..row.as_ref().column_count()).map(|i| {
                Ok(match row.get_ref(i)? {
                    ValueRef::Null => "NULL".to_string(),
                    ValueRef::Integer(value) => value.to_string(),
                    ValueRef::Real(value) => value.to_string(),
                    ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                    ValueRef::Blob(bytes) => hex(bytes),
                })
            }))?;
            if table.truncated {
                break;
            }
        }
        output = Some(table.finish());
    }
    output.context("Enter a SQL statement")
}
