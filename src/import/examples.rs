use anyhow::{Context, Result};

use super::{ImportTable, Mode, Plan};

pub struct Example {
    pub title: &'static str,
    pub question: &'static str,
    files: &'static [File],
}

struct File {
    name: &'static str,
    data: &'static [u8],
    references: &'static [(&'static str, &'static str)],
}

macro_rules! csv {
    ($dir:literal, $name:literal $(, $column:literal => $parent:literal)*) => {
        File {
            name: $name,
            data: include_bytes!(concat!("../../examples/", $dir, "/", $name, ".csv")),
            references: &[$(($column, $parent)),*],
        }
    };
}

pub static EXAMPLES: [Example; 3] = [
    Example {
        title: "Taipei bike share",
        question: "Which routes get the most rides?",
        files: &[
            csv!("bikeshare", "stations"),
            csv!("bikeshare", "trips", "start_station_id" => "stations", "end_station_id" => "stations"),
        ],
    },
    Example {
        title: "Bookshop orders",
        question: "Which books sell together?",
        files: &[
            csv!("bookshop", "customers"),
            csv!("bookshop", "books"),
            csv!("bookshop", "orders", "customer_id" => "customers"),
            csv!("bookshop", "order_items", "order_id" => "orders", "book_id" => "books"),
        ],
    },
    Example {
        title: "Air quality",
        question: "Which gaps match maintenance windows?",
        files: &[
            csv!("air_quality", "sites"),
            csv!("air_quality", "readings", "site_id" => "sites"),
            csv!("air_quality", "maintenance", "site_id" => "sites"),
        ],
    },
];

impl Example {
    pub fn plan(&self) -> Result<Plan> {
        let mut tables: Vec<ImportTable> = Vec::new();
        for file in self.files {
            let mut table = ImportTable::new(file.name, file.data.into())?;
            table.primary_key = Some(0);
            for &(column, parent) in file.references {
                let i = tables
                    .iter()
                    .position(|t| t.name == parent)
                    .context("Missing parent table")?;
                let key = table
                    .columns
                    .iter_mut()
                    .find(|c| c.name == column)
                    .context("Missing foreign key")?;
                key.parent = Some(i);
            }
            tables.push(table);
        }
        Ok(Plan {
            tables,
            mode: Mode::Create,
        })
    }
}
