mod examples;
mod parse;

use std::{collections::HashSet, fs, io::Read, path::Path};

use anyhow::{Context, Result, ensure};
use bytes::Bytes;

pub use examples::EXAMPLES;
pub use parse::{Column, Kind};

use crate::config;

const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub enum Source {
    Example(usize),
    File(String),
}

impl Source {
    pub fn preview(&self) -> Result<Plan> {
        match self {
            Self::Example(i) => EXAMPLES[*i].plan(),
            Self::File(path) => Plan::load(path),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Create,
    Append,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub tables: Vec<ImportTable>,
    pub mode: Mode,
}

#[derive(Clone, Debug)]
pub struct ImportTable {
    pub name: String,
    pub columns: Vec<Column>,
    pub primary_key: Option<usize>,
    pub count: usize,
    pub sample: Vec<Vec<String>>,
    bytes: Bytes,
}

impl Plan {
    fn load(input: &str) -> Result<Self> {
        ensure!(!input.is_empty(), "Enter a CSV path");
        let path = config::resolve(Path::new(input))?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("Expected a CSV file name")?;
        let meta = fs::metadata(&path).with_context(|| format!("Cannot read {input}"))?;
        ensure!(meta.is_file(), "Choose a regular CSV file");
        ensure!(meta.len() <= MAX_BYTES, "CSV exceeds 16 MiB");
        let mut bytes = Vec::new();
        fs::File::open(&path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "CSV exceeds 16 MiB");
        Self::from_csv(name, bytes)
    }

    pub fn from_csv(name: &str, bytes: impl Into<Bytes>) -> Result<Self> {
        Ok(Self {
            tables: vec![ImportTable::new(name, bytes.into())?],
            mode: Mode::Create,
        })
    }

    pub fn validate(&self) -> Result<()> {
        let mut names = HashSet::new();
        for table in &self.tables {
            validate_name(&table.name)?;
            ensure!(
                names.insert(table.name.to_lowercase()),
                "Duplicate table name '{}'",
                table.name
            );
            if self.mode == Mode::Append {
                continue;
            }
            if let Some(i) = table.primary_key {
                table.columns[i].check_key()?;
            }
            let mut reader = table.reader();
            let mut row = csv::StringRecord::new();
            while reader.read_record(&mut row)? {
                let number = reader.position().record();
                for (col, value) in table.columns.iter().zip(&row) {
                    col.check(value)
                        .with_context(|| format!("Record {number}, {}", col.name))?;
                }
            }
        }
        Ok(())
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        (1..=63).contains(&name.len()) && !name.contains(char::is_control) && name == name.trim(),
        "Use a name of 1 to 63 bytes without controls or outer spaces"
    );
    Ok(())
}

impl ImportTable {
    fn new(name: &str, bytes: Bytes) -> Result<Self> {
        let (columns, count, sample) = parse::parse(&bytes)?;
        Ok(Self {
            name: name.to_owned(),
            columns,
            count,
            sample,
            primary_key: None,
            bytes,
        })
    }

    pub fn reader(&self) -> csv::Reader<&[u8]> {
        csv::Reader::from_reader(&*self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_schema_overrides_against_all_rows() -> Result<()> {
        let mut plan = Plan::from_csv("stops", "number,name\n7,River\n,Bridge\n")?;
        plan.tables[0].columns[0].nullable = false;
        let err = plan.validate().unwrap_err();
        assert!(err.to_string().contains("Record 3, number"));
        plan.tables[0].columns[0].nullable = true;
        plan.tables[0].columns[1].kind = Kind::Integer;
        let err = plan.validate().unwrap_err();
        assert!(err.to_string().contains("Record 2, name"));
        Ok(())
    }

    #[test]
    fn rejects_non_files_and_large_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        assert!(Plan::load(dir.path().to_str().unwrap()).is_err());
        let path = dir.path().join("huge.csv");
        fs::File::create(&path)?.set_len(MAX_BYTES + 1)?;
        let err = Plan::load(path.to_str().unwrap()).unwrap_err();
        assert!(err.to_string().contains("16 MiB"));
        Ok(())
    }
}
