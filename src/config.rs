use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;
use url::Url;

use crate::model::Engine;

pub type Connections = BTreeMap<Engine, String>;

pub fn resolve(path: &Path) -> Result<PathBuf> {
    ensure!(!path.as_os_str().is_empty(), "Empty configuration path");
    if let Ok(suffix) = path.strip_prefix("~") {
        return Ok(std::env::home_dir()
            .context("No home directory")?
            .join(suffix));
    }
    Ok(path.to_owned())
}

pub fn load(path: &Path) -> Result<Connections> {
    match fs::read_to_string(path) {
        Ok(content) if !content.trim().is_empty() => {
            yaml_serde::from_str(&content).context("Invalid DBTerm configuration")
        }
        Ok(_) => Ok(Connections::new()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Connections::new()),
        Err(e) => Err(e.into()),
    }
}

pub fn save(path: &Path, engine: Engine, template: &str) -> Result<()> {
    let mut connections = load(path)?;
    connections.insert(engine, template.to_string());
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    yaml_serde::to_writer(&mut tmp, &connections)?;
    tmp.persist(path)?;
    Ok(())
}

pub fn template(engine: Engine, uri: &str) -> Option<String> {
    if engine == Engine::Sqlite {
        if uri == ":memory:" {
            return Some(uri.to_owned());
        }
        if uri.starts_with("file:") {
            return (uri.starts_with("file:/") && !uri.contains('?')).then(|| uri.into());
        }
        return fs::canonicalize(uri)
            .ok()?
            .into_os_string()
            .into_string()
            .ok();
    }
    if engine == Engine::MySql && !uri.starts_with("mysql://") {
        let (credentials, address) = uri.rsplit_once("@tcp(")?;
        let user = credentials.split(':').next()?;
        if address
            .split_once('?')
            .is_some_and(|(_, query)| query != "tls=true")
        {
            return None;
        }
        return Some(format!("{user}:@tcp({address}"));
    }
    let mut url = Url::parse(uri).ok()?;
    if url.host().is_none() || url.fragment().is_some() {
        return None;
    }
    if let Some(query) = url.query() {
        match (engine, query) {
            (Engine::MySql, "tls=true")
            | (Engine::Postgres, "sslmode=disable" | "sslmode=prefer" | "sslmode=require") => {}
            _ => return None,
        }
    }
    url.set_password(None).ok()?;
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_home_and_rejects_empty_paths() {
        assert_eq!(
            resolve(Path::new("~/.dbterm/config.yaml")).unwrap(),
            std::env::home_dir().unwrap().join(".dbterm/config.yaml")
        );
        assert!(resolve(Path::new("")).is_err());
    }

    #[test]
    fn saves_multiple_templates_privately_and_preserves_invalid_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.yaml");
        assert!(load(&path).unwrap().is_empty());
        assert!(!path.exists());
        save(&path, Engine::Sqlite, "./test.db").unwrap();
        save(&path, Engine::MySql, "me:@tcp(localhost)/demo").unwrap();
        assert_eq!(load(&path).unwrap()[&Engine::Sqlite], "./test.db");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(&path, "unknown: other configuration").unwrap();
        assert!(save(&path, Engine::Sqlite, "example.db").is_err());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "unknown: other configuration"
        );
    }

    #[test]
    fn templates_exclude_credentials_and_decline_unrecognized_options() {
        for (engine, uri, expected) in [
            (
                Engine::MySql,
                "me:p@ss@tcp(host:3306)/demo",
                "me:@tcp(host:3306)/demo",
            ),
            (
                Engine::MySql,
                "mysql://me:p%40ss@host/demo",
                "mysql://me@host/demo",
            ),
            (
                Engine::Postgres,
                "postgres://me:pw@host/db?sslmode=require",
                "postgres://me@host/db?sslmode=require",
            ),
        ] {
            assert_eq!(template(engine, uri).as_deref(), Some(expected));
        }
        assert!(template(Engine::Postgres, "postgres://host/db?password=secret").is_none());
        assert!(template(Engine::Sqlite, "file:db?key=secret").is_none());
    }
}
