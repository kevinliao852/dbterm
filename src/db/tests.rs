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

fn verify_csv(engine: Engine, uri: &str) -> Result<()> {
    let mut db = Session::connect(engine, uri)?;
    let name = format!("dbterm_test_\"`{}", std::process::id());
    let table = quote(engine, &name);
    let csv = "id,select,price,code,note\n1,\"O'Brien, 台北\",1.5,007,\n";
    let mut plan = Plan::from_csv(&name, csv)?;
    plan.tables[0].primary_key = Some(0);

    db.query("CREATE TEMPORARY TABLE manual_work (n INTEGER)")?;
    db.query("BEGIN")?;
    db.query("INSERT INTO manual_work VALUES (1)")?;
    assert!(db.import(&plan).is_err());
    assert_eq!(rows(db.query("SELECT n FROM manual_work")?), [["1"]]);
    db.query("ROLLBACK")?;
    assert!(rows(db.query("SELECT n FROM manual_work")?).is_empty());

    db.import(&plan)?;
    assert!(db.import(&plan).is_err());
    let select = format!("SELECT * FROM {table} ORDER BY id");
    assert_eq!(
        rows(db.query(&select)?),
        [["1", "O'Brien, 台北", "1.5", "007", "NULL"]]
    );

    let append = |db: &mut Session, csv| {
        let mut batch = Plan::from_csv(&name, csv)?;
        batch.mode = crate::import::Mode::Append;
        db.import(&batch)
    };
    let err = append(&mut db, "code,price,select,id\n001,3,x,2\n002,1,y,1\n").unwrap_err();
    assert!(err.to_string().contains("record 3"));
    assert_eq!(rows(db.query(&select)?).len(), 1);
    append(&mut db, "code,price,select,id\n001,3,x,2\n")?;
    assert_eq!(rows(db.query(&select)?)[1][3], "001");
    db.query(&format!("DROP TABLE {table}"))?;

    let mut demo = crate::import::EXAMPLES[0].plan()?;
    let stations = format!("dbterm_stations_{}", std::process::id());
    let trips = format!("dbterm_trips_{}", std::process::id());
    demo.tables[0].name.clone_from(&stations);
    demo.tables[1].name.clone_from(&trips);
    db.query(&format!("CREATE TEMPORARY TABLE {trips} (n INTEGER)"))?;
    assert!(db.import(&demo).is_err());
    assert!(db.query(&format!("SELECT * FROM {stations}")).is_err());
    db.query(&format!("DROP TABLE {trips}"))?;
    db.import(&demo)?;
    let join = format!(
        "SELECT COUNT(*) FROM {trips} t JOIN {stations} s ON t.start_station_id = s.station_id"
    );
    assert_eq!(rows(db.query(&join)?), [["36"]]);
    let invalid = format!("UPDATE {trips} SET start_station_id = -1");
    assert!(db.query(&invalid).is_err());
    db.query(&format!("DROP TABLE {trips}"))?;
    db.query(&format!("DROP TABLE {stations}"))?;
    Ok(())
}

#[test]
fn sqlite_csv() -> Result<()> {
    verify_csv(Engine::Sqlite, ":memory:")
}

#[test]
#[ignore = "requires DBTERM_TEST_POSTGRES"]
fn postgres_csv() -> Result<()> {
    verify_csv(Engine::Postgres, &env::var("DBTERM_TEST_POSTGRES")?)
}

#[test]
#[ignore = "requires DBTERM_TEST_MYSQL"]
fn mysql_csv() -> Result<()> {
    let uri = env::var("DBTERM_TEST_MYSQL")?;
    verify_csv(Engine::MySql, &uri)?;
    let mut db = Session::connect(Engine::MySql, &uri)?;
    db.query("CREATE TEMPORARY TABLE only_memory (id INTEGER) ENGINE=MEMORY")?;
    let mut plan = Plan::from_csv("only_memory", "id\n1\n")?;
    plan.mode = crate::import::Mode::Append;
    assert!(db.import(&plan).is_err());
    assert!(rows(db.query("SELECT id FROM only_memory")?).is_empty());
    db.query("CREATE TEMPORARY TABLE read_only_test (id INTEGER) ENGINE=InnoDB")?;
    db.query("SET SESSION TRANSACTION READ ONLY")?;
    plan.tables[0].name = "read_only_test".to_owned();
    assert!(db.import(&plan).is_err());
    assert!(rows(db.query("SELECT id FROM read_only_test")?).is_empty());
    Ok(())
}

#[test]
fn examples_support_joins_missing_data_and_unmatched_rows() -> Result<()> {
    let mut db = Session::connect(Engine::Sqlite, ":memory:")?;
    for example in &crate::import::EXAMPLES {
        let plan = example.plan()?;
        db.import(&plan)?;
        for table in &plan.tables {
            let count = format!("SELECT COUNT(*) FROM {}", table.name);
            assert_eq!(rows(db.query(&count)?)[0][0], table.count.to_string());
        }
    }
    assert!(rows(db.query("PRAGMA foreign_key_check")?).is_empty());
    assert_eq!(
        rows(db.query(
            "SELECT COUNT(*) FROM customers c
            WHERE NOT EXISTS (SELECT 1 FROM orders o WHERE o.customer_id = c.customer_id)"
        )?),
        [["2"]]
    );
    assert_eq!(
        rows(db.query(
            "SELECT COUNT(*), COUNT(r.pm25)
            FROM trips t JOIN stations s ON s.station_id = t.start_station_id
            JOIN sites a ON a.district = s.district
            JOIN readings r ON r.site_id = a.site_id
              AND substr(r.observed_at, 1, 13) = substr(t.started_at, 1, 13)"
        )?),
        [["33", "30"]]
    );
    Ok(())
}
