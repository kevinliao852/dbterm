use anyhow::{Context, Result, ensure};
use rusqlite::{
    Batch, Connection, fallible_iterator::FallibleIterator, params_from_iter, types::ValueRef,
};

use super::{Output, Table, hex, import::targets};
use crate::{import::Plan, model::Engine};

pub(super) fn connect(uri: &str) -> Result<Connection> {
    let db = Connection::open(uri)?;
    db.query_row("PRAGMA schema_version", [], |_| Ok(()))?;
    Ok(db)
}

pub(super) fn import(db: &mut Connection, plan: &Plan) -> Result<()> {
    ensure!(
        db.is_autocommit(),
        "Finish the current transaction before importing"
    );
    let tx = db.transaction()?;
    for target in targets(plan, Engine::Sqlite, None) {
        if let Some(sql) = &target.create {
            let shadowed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_temp_schema WHERE name = ? COLLATE NOCASE)",
                [&target.table.name],
                |row| row.get(0),
            )?;
            ensure!(!shadowed, "Temporary table {} already exists", target.name);
            tx.execute(sql, [])?;
        }
        let mut insert = tx.prepare(&target.insert)?;
        for (i, row) in target.table.reader().records().enumerate() {
            let row = row?;
            let fields = row.iter().map(|s| (!s.is_empty()).then_some(s));
            let count = insert
                .execute(params_from_iter(fields))
                .with_context(|| target.row_error(i))?;
            ensure!(count == 1, "{} was skipped", target.row_error(i));
        }
    }
    tx.commit()?;
    Ok(())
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
        let mut table = Table::new(statement.column_names().map(str::to_owned).collect());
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
