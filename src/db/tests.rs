use super::*;
use std::env;

fn rows(output: Output) -> Vec<Vec<String>> {
    let Output::Rows {
        rows,
        truncated: false,
        ..
    } = output
    else {
        panic!("expected an untruncated result, got {output:?}")
    };
    rows
}

fn verify_session(db: &mut Session, create: &str) -> Result<()> {
    db.query(create)?;
    let Output::Rows {
        columns,
        rows: initial_rows,
        ..
    } = db.query("SELECT id, name FROM dbterm_test")?
    else {
        panic!("empty tables still have columns")
    };
    let no_rows: [Vec<String>; 0] = [];
    assert_eq!(columns, ["id", "name"]);
    assert_eq!(initial_rows, no_rows);

    db.query("BEGIN")?;
    let insert = "INSERT INTO dbterm_test VALUES (1, 'Ada'), (2, NULL)";
    assert!(matches!(db.query(insert)?, Output::Affected(2)));
    assert!(db.query_read_only("SELECT 1").is_err());
    let select = "SELECT id, name FROM dbterm_test ORDER BY id";
    assert_eq!(rows(db.query(select)?), [["1", "Ada"], ["2", "NULL"]]);
    db.query("ROLLBACK")?;
    assert_eq!(rows(db.query(select)?), no_rows);

    assert!(db.query("SELECT * FROM dbterm_missing_table").is_err());
    db.query(insert)?;
    assert_eq!(
        rows(db.query_read_only(select)?),
        [["1", "Ada"], ["2", "NULL"]]
    );
    assert!(db.query_read_only("DELETE FROM dbterm_test").is_err());
    assert_eq!(rows(db.query(select)?).len(), 2);
    assert!(
        db.query("SELECT 1; SELECT * FROM dbterm_missing_table")
            .is_err()
    );
    assert_eq!(rows(db.query("SELECT 1; SELECT 2")?), [["2"]]);
    Ok(())
}

#[test]
fn sqlite_session_survives_edits_transactions_and_errors() -> Result<()> {
    let mut db = Session::connect(Engine::Sqlite, ":memory:")?;
    verify_session(
        &mut db,
        "CREATE TABLE dbterm_test (id INTEGER PRIMARY KEY, name TEXT)",
    )
}

#[test]
fn sqlite_schema_contains_only_definitions() -> Result<()> {
    let mut db = Session::connect(Engine::Sqlite, ":memory:")?;
    assert_eq!(db.schema()?, "(database has no tables)");
    db.query(
        "CREATE TABLE users (name TEXT);
        INSERT INTO users VALUES ('secret');
        CREATE VIEW names AS SELECT name FROM users",
    )?;
    assert_eq!(
        db.schema()?,
        "CREATE VIEW names AS SELECT name FROM users;\nCREATE TABLE users (name TEXT);"
    );
    assert_eq!(
        rows(db.query("SELECT name, -12, 3.5, x'00FF', '' FROM names")?),
        [["secret", "-12", "3.5", "0x00ff", ""]]
    );
    assert!(db.query_read_only("SELECT 1; DELETE FROM users").is_err());
    assert_eq!(
        rows(db.query_read_only("SELECT COUNT(*) FROM users;")?),
        [["1"]]
    );
    Ok(())
}

#[test]
fn sqlite_file_reopens_with_saved_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("local.db");
    let path = path.to_str().unwrap();
    let mut db = Session::connect(Engine::Sqlite, path)?;
    db.query("CREATE TABLE test AS SELECT 'hello' AS greeting")?;
    drop(db);
    let mut db = Session::connect(Engine::Sqlite, path)?;
    assert_eq!(rows(db.query("SELECT * FROM test")?), [["hello"]]);
    Ok(())
}

#[test]
fn sqlite_caps_rows_without_truncating_the_next_result() -> Result<()> {
    let mut db = Session::connect(Engine::Sqlite, ":memory:")?;
    let query = "WITH RECURSIVE seq(n) AS (
        VALUES (1) UNION ALL SELECT n+1 FROM seq WHERE n < 10001
    ) SELECT n FROM seq";
    let Output::Rows {
        rows: data,
        truncated,
        ..
    } = db.query(query)?
    else {
        panic!("expected rows")
    };
    assert!(truncated);
    assert_eq!(data.len(), 10_000);
    assert_eq!(data.last().unwrap(), &["10000"]);
    assert!(matches!(
        db.query("SELECT printf('%09000000d', 1)")?,
        Output::Rows { truncated: true, rows, .. } if rows.is_empty()
    ));
    assert_eq!(rows(db.query("SELECT 'ok'")?), [["ok"]]);
    Ok(())
}

#[test]
#[ignore = "requires DBTERM_TEST_POSTGRES"]
fn postgres_session() -> Result<()> {
    let mut db = Session::connect(Engine::Postgres, &env::var("DBTERM_TEST_POSTGRES")?)?;
    db.query("CREATE TEMPORARY TABLE schema_probe (id INTEGER)")?;
    assert!(db.schema()?.contains(".schema_probe.id integer"));
    assert_eq!(
        rows(db.query_read_only("SELECT current_setting('transaction_read_only')")?),
        [["on"]]
    );
    verify_session(
        &mut db,
        "CREATE TEMPORARY TABLE dbterm_test (id INTEGER PRIMARY KEY, name TEXT)",
    )
}

#[test]
#[ignore = "requires DBTERM_TEST_MYSQL"]
fn mysql_session() -> Result<()> {
    let mut db = Session::connect(Engine::MySql, &env::var("DBTERM_TEST_MYSQL")?)?;
    verify_session(
        &mut db,
        "CREATE TEMPORARY TABLE dbterm_test (id INTEGER PRIMARY KEY, name TEXT) ENGINE=InnoDB",
    )?;
    db.query("USE information_schema")?;
    assert!(
        db.schema()?
            .to_lowercase()
            .contains("information_schema.columns.column_name varchar")
    );
    Ok(())
}
