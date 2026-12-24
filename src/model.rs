use serde::{Deserialize, Serialize};
use sqlparser::dialect::{Dialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    MySql,
    Postgres,
    #[serde(alias = "sqlite3")]
    Sqlite,
}

impl Engine {
    pub const ALL: [Self; 3] = [Self::MySql, Self::Postgres, Self::Sqlite];

    pub fn label(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::Postgres => "PostgreSQL",
            Self::Sqlite => "SQLite",
        }
    }

    pub fn dialect(self) -> &'static str {
        match self {
            Self::MySql => "mysql",
            Self::Postgres => "postgres",
            Self::Sqlite => "sqlite",
        }
    }

    pub fn parser_dialect(self) -> &'static dyn Dialect {
        match self {
            Self::MySql => &MySqlDialect {},
            Self::Postgres => &PostgreSqlDialect {},
            Self::Sqlite => &SQLiteDialect {},
        }
    }

    pub fn template(self) -> &'static str {
        match self {
            Self::MySql => "root:password@tcp(localhost:3306)/database",
            Self::Postgres => "postgres://user:password@localhost:5432/database?sslmode=disable",
            Self::Sqlite => "./database.db",
        }
    }
}

#[derive(Debug)]
pub enum Output {
    Rows {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        truncated: bool,
    },
    Affected(u64),
}

#[derive(Debug, Clone, Deserialize)]
pub struct Suggestion {
    pub sql: String,
    pub explanation: String,
}
