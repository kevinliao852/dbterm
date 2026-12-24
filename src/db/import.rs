use crate::{
    import::{ImportTable, Kind, Mode, Plan},
    model::Engine,
};

pub fn quote(engine: Engine, identifier: &str) -> String {
    let q = if engine == Engine::MySql { '`' } else { '"' };
    let escaped = identifier.replace(q, &format!("{q}{q}"));
    format!("{q}{escaped}{q}")
}

pub(super) struct Target<'a> {
    pub table: &'a ImportTable,
    pub name: String,
    pub create: Option<String>,
    pub insert: String,
}

impl Target<'_> {
    pub fn row_error(&self, row: usize) -> String {
        format!("{}: CSV record {}", self.table.name, row + 2)
    }
}

pub(super) fn targets<'a>(
    plan: &'a Plan,
    engine: Engine,
    staging: Option<&'a str>,
) -> impl Iterator<Item = Target<'a>> {
    let name = move |i: usize| {
        staging.map_or_else(
            || quote(engine, &plan.tables[i].name),
            |id| quote(engine, &format!("dbterm_import_{id}_{i}")),
        )
    };
    plan.tables.iter().enumerate().map(move |(i, table)| {
        let columns: Vec<_> = table
            .columns
            .iter()
            .map(|c| quote(engine, &c.name))
            .collect();
        let create = (plan.mode == Mode::Create).then(|| {
            let mut defs = Vec::new();
            for (j, column) in table.columns.iter().enumerate() {
                let ty = match (column.kind, engine) {
                    (Kind::Integer, Engine::Sqlite) => "INTEGER",
                    (Kind::Integer, _) => "BIGINT",
                    (Kind::Real, Engine::Sqlite) => "REAL",
                    (Kind::Real, _) => "DOUBLE PRECISION",
                    (Kind::Text, Engine::MySql) => "LONGTEXT",
                    (Kind::Text, _) => "TEXT",
                };
                let constraint = if table.primary_key == Some(j) {
                    " PRIMARY KEY"
                } else if column.nullable {
                    ""
                } else {
                    " NOT NULL"
                };
                defs.push(format!("{} {ty}{constraint}", columns[j]));
            }
            for (col, local) in table.columns.iter().zip(&columns) {
                if let Some(parent) = col.parent {
                    let key = quote(engine, &plan.tables[parent].columns[0].name);
                    defs.push(format!(
                        "FOREIGN KEY ({local}) REFERENCES {} ({key})",
                        name(parent)
                    ));
                }
            }
            let options = if engine == Engine::MySql {
                " ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"
            } else {
                ""
            };
            format!("CREATE TABLE {} ({}){options}", name(i), defs.join(", "))
        });
        let parameters = (1..=columns.len())
            .map(|n| match engine {
                Engine::Postgres => format!("${n}"),
                _ => "?".to_owned(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let insert = if engine == Engine::Sqlite {
            "INSERT OR ABORT"
        } else {
            "INSERT"
        };
        let name = name(i);
        let insert = format!(
            "{insert} INTO {name} ({}) VALUES ({parameters})",
            columns.join(", ")
        );
        Target {
            table,
            name,
            create,
            insert,
        }
    })
}
