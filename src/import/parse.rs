use std::collections::HashSet;

use anyhow::{Context, Result, ensure};

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub kind: Kind,
    pub nullable: bool,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Integer,
    Real,
    Text,
}

impl Column {
    pub fn check_key(&self) -> Result<()> {
        ensure!(
            self.kind == Kind::Integer && !self.nullable,
            "A primary key needs a non-null integer column"
        );
        Ok(())
    }

    pub(super) fn check(&self, value: &str) -> Result<()> {
        match self.kind {
            _ if value.is_empty() => ensure!(self.nullable, "Cannot be NULL"),
            Kind::Integer => ensure!(
                value.parse::<i64>().is_ok(),
                "Expected a signed 64-bit integer"
            ),
            Kind::Real => ensure!(
                value.parse::<f64>().is_ok_and(f64::is_finite),
                "Expected a finite number"
            ),
            Kind::Text => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Inferred {
    Empty,
    Integer,
    WideInteger,
    Real,
    Text,
}

impl Inferred {
    fn classify(value: &str) -> Self {
        let unsigned = value.strip_prefix(['-', '+']).unwrap_or(value);
        if unsigned.starts_with('0') && unsigned.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {
            return Self::Text;
        }
        if let Ok(n) = value.parse::<i64>() {
            return if n.unsigned_abs() <= 1 << f64::MANTISSA_DIGITS {
                Self::Integer
            } else {
                Self::WideInteger
            };
        }
        if !unsigned.contains(['.', 'e', 'E']) {
            return Self::Text;
        }
        let mantissa = unsigned.split(['e', 'E']).next().unwrap();
        let digits = mantissa
            .bytes()
            .filter(u8::is_ascii_digit)
            .skip_while(|&b| b == b'0')
            .count();
        match value.parse::<f64>() {
            Ok(n) if digits <= f64::DIGITS as usize && (n.is_normal() || digits == 0) => Self::Real,
            _ => Self::Text,
        }
    }

    fn merge(self, next: Self) -> Self {
        use Inferred::{Empty, Integer, Real, Text, WideInteger};
        match (self, next) {
            (Empty, x) | (x, Empty) => x,
            (Text, _) | (_, Text) | (WideInteger, Real) | (Real, WideInteger) => Text,
            (WideInteger, _) | (_, WideInteger) => WideInteger,
            (Real, _) | (_, Real) => Real,
            (Integer, Integer) => Integer,
        }
    }
}

fn check_quotes(bytes: &[u8]) -> Result<()> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut open = None;
    for (i, &byte) in bytes.iter().enumerate() {
        if byte != b'"' {
            continue;
        }
        let neighbor = if open.take().is_some() {
            bytes.get(i + 1)
        } else {
            open = Some(i);
            bytes[..i].last()
        };
        ensure!(
            matches!(neighbor, None | Some(b',' | b'\n' | b'\r' | b'"')),
            "Invalid CSV quote at byte {}",
            i + 1
        );
    }
    if let Some(i) = open {
        anyhow::bail!("Unclosed CSV quote at byte {}", i + 1);
    }
    Ok(())
}

type Preview = (Vec<Column>, usize, Vec<Vec<String>>);

pub fn parse(bytes: &[u8]) -> Result<Preview> {
    ensure!(!bytes.contains(&0), "CSV contains a NUL byte");
    check_quotes(bytes)?;
    let mut reader = csv::Reader::from_reader(bytes);
    let headers = reader.headers()?;
    ensure!(!headers.is_empty(), "Missing CSV header");
    ensure!(headers.len() <= 256, "CSV exceeds 256 columns");
    let mut seen = HashSet::new();
    let mut columns = Vec::with_capacity(headers.len());
    for (i, raw) in headers.iter().enumerate() {
        let name = raw.trim_matches(|c: char| c.is_whitespace() && !c.is_control());
        super::validate_name(name).with_context(|| format!("Column {}", i + 1))?;
        ensure!(
            seen.insert(name.to_lowercase()),
            "Duplicate CSV column '{name}'"
        );
        columns.push(Column {
            name: name.to_owned(),
            kind: Kind::Text,
            nullable: false,
            parent: None,
        });
    }
    let mut types = vec![Inferred::Empty; columns.len()];
    let mut count = 0;
    let mut sample = Vec::new();
    let mut record = csv::StringRecord::new();
    while reader.read_record(&mut record)? {
        for ((column, ty), value) in columns.iter_mut().zip(&mut types).zip(&record) {
            if value.is_empty() {
                column.nullable = true;
            } else if !matches!(ty, Inferred::Text) {
                *ty = ty.merge(Inferred::classify(value));
            }
        }
        if count < 5 {
            sample.push(record.iter().map(preview_cell).collect());
        }
        count += 1;
    }
    ensure!(count > 0, "CSV needs at least one data row");
    for (column, ty) in columns.iter_mut().zip(types) {
        column.kind = match ty {
            Inferred::Empty | Inferred::Text => Kind::Text,
            Inferred::Integer | Inferred::WideInteger => Kind::Integer,
            Inferred::Real => Kind::Real,
        };
    }
    Ok((columns, count, sample))
}

fn preview_cell(value: &str) -> String {
    match value.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_utf8_and_keeps_values_verbatim() -> Result<()> {
        let csv = "\u{feff} id ,note,code,missing\r\n1,\" 臺北, \"\"hello\"\"\n\",001,\r\n";
        let (cols, count, rows) = parse(csv.as_bytes())?;
        assert_eq!(count, 1);
        assert_eq!(cols[0].name, "id");
        assert_eq!(rows, [["1", " 臺北, \"hello\"\n", "001", ""]]);
        assert!(!cols[1].nullable);
        assert!(cols[3].nullable);
        assert_eq!(cols[2].kind, Kind::Text);
        assert_eq!(cols[3].kind, Kind::Text);
        Ok(())
    }

    #[test]
    fn widens_types_even_after_preview() -> Result<()> {
        let csv = format!(
            "a,b,c,d\n{}-3.5,abc,,-9223372036854775808\n",
            "1,2,3,4\n".repeat(5)
        );
        let (cols, count, rows) = parse(csv.as_bytes())?;
        assert_eq!((count, rows.len()), (6, 5));
        assert_eq!(cols[0].kind, Kind::Real);
        assert_eq!(cols[1].kind, Kind::Text);
        assert_eq!(cols[2].kind, Kind::Integer);
        assert!(cols[2].nullable);
        assert_eq!(cols[3].kind, Kind::Integer);
        Ok(())
    }

    #[test]
    fn does_not_round_identifiers_or_high_precision_numbers() -> Result<()> {
        let (cols, _, _) = parse(b"a,b,c,d,e,f,g\n9007199254740993,9223372036854775808,0.1234567890123456789,1e-9999,NaN,1e309,1.25\n1.5,0,0,0,0,0,9007199254740993\n")?;
        assert!(cols.iter().all(|col| col.kind == Kind::Text));
        let mut col = cols[0].clone();
        col.kind = Kind::Integer;
        assert!(col.check("01").is_ok());
        assert!(col.check("1.0").is_err());
        col.kind = Kind::Real;
        assert!(col.check("NaN").is_err());
        assert!(col.check("1.5").is_ok());
        Ok(())
    }

    #[test]
    fn bounds_preview_cells_and_headers() -> Result<()> {
        let field = "臺".repeat(100);
        let csv = format!("name\n{field}");
        let (_, _, rows) = parse(csv.as_bytes())?;
        assert_eq!(rows[0][0], format!("{}…", "臺".repeat(80)));
        assert!(parse(format!("{field}\n1").as_bytes()).is_err());
        let headers = (0..257)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert!(parse(format!("{headers}\n{headers}").as_bytes()).is_err());
        Ok(())
    }

    #[test]
    fn rejects_invalid_csv() {
        for bytes in [
            b"".as_slice(),
            b"h\n",
            b"a,A \n1,2",
            b"a,\n1,2",
            b"a\nb,c",
            b"a,b\n1",
            b"a\n\xff",
            b"a\nb\0",
            b"a\tb\n1",
            b"id,text\n1,\"unfinished\n2,lost",
            b"id,text\n1,\"extra\"characters",
            b"id,text\n1,un\"quoted",
        ] {
            assert!(parse(bytes).is_err(), "{bytes:?}");
        }
    }
}
