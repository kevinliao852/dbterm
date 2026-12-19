use std::{io::ErrorKind, net::ToSocketAddrs};

use ::mysql::{
    AccessMode, Conn, DriverError, Error, Opts, OptsBuilder, SslOpts, TxOpts, Value,
    prelude::Queryable,
};
use anyhow::{Context, Result, bail, ensure};
use url::Url;

use super::{CONNECT_TIMEOUT, Output, Table, hex};

pub(super) fn connect(uri: &str) -> Result<Conn> {
    let opts = options(uri)?;
    let result = Conn::new(opts.clone());
    // mysql stops at the first refused address. Binding selects the other loopback
    // family without changing the hostname used for TLS certificate verification.
    if let Err(Error::DriverError(DriverError::CouldNotConnect(Some((.., kind))))) = &result
        && *kind == ErrorKind::ConnectionRefused
        && opts.get_ip_or_hostname() == "localhost"
        && let Some(other) = ("localhost", 0).to_socket_addrs()?.nth(1)
        && other.ip().is_loopback()
    {
        return Ok(Conn::new(
            OptsBuilder::from_opts(opts).bind_address(Some(other)),
        )?);
    }
    Ok(result?)
}

fn options(uri: &str) -> Result<Opts> {
    let (mut url, credentials) = if uri.starts_with("mysql://") {
        (Url::parse(uri)?, None)
    } else {
        let (auth, rest) = uri
            .rsplit_once("@tcp(")
            .context("Use user:password@tcp(host:port)/database or mysql://")?;
        let (address, db) = rest
            .split_once(")/")
            .context("Expected tcp(host:port)/database")?;
        let (user, pass) = auth.split_once(':').unwrap_or((auth, ""));
        (
            Url::parse(&format!("mysql://{address}/{db}"))?,
            Some((user, pass)),
        )
    };
    ensure!(
        url.fragment().is_none() && url.path().matches('/').count() <= 1,
        "Invalid MySQL database name"
    );
    let mut tls = false;
    let mut params = Vec::new();
    for (name, value) in url.query_pairs() {
        match (name.as_ref(), value.as_ref()) {
            ("tls", "true") => tls = true,
            ("tls", "false") | ("parseTime", "true" | "false") => {}
            ("tls", _) => bail!("Use tls=true for certificate-verified TLS"),
            _ => params.push((name.into_owned(), value.into_owned())),
        }
    }
    url.set_query(None);
    if !params.is_empty() {
        url.query_pairs_mut().extend_pairs(params);
    }
    let opts = Opts::from_url(url.as_str())?;
    let timeout = opts.get_tcp_connect_timeout().unwrap_or(CONNECT_TIMEOUT);
    let mut builder = OptsBuilder::from_opts(opts)
        .prefer_socket(false)
        .tcp_connect_timeout(Some(timeout));
    if let Some((user, pass)) = credentials {
        builder = builder.user(Some(user)).pass(Some(pass));
    }
    if tls {
        builder = builder.ssl_opts(SslOpts::default());
    }
    Ok(builder.into())
}

pub(super) fn query_read_only(db: &mut Conn, sql: &str) -> Result<Output> {
    let opts = TxOpts::default().set_access_mode(Some(AccessMode::ReadOnly));
    let mut tx = db.start_transaction(opts)?;
    let result = query(&mut tx, sql);
    tx.rollback()?;
    result
}

pub(super) fn query(db: &mut impl Queryable, sql: &str) -> Result<Output> {
    let mut result = db.query_iter(sql)?;
    let mut output = None;
    while let Some(set) = result.iter() {
        let columns: Vec<_> = set
            .columns()
            .as_ref()
            .iter()
            .map(|c| c.name_str().into_owned())
            .collect();
        let affected = set.affected_rows();
        let mut table = Table::new(columns);
        for row in set {
            let row = row?;
            table.push(row.columns_ref().iter().enumerate().map(|(i, column)| {
                Ok(match &row[i] {
                    Value::NULL => "NULL".to_string(),
                    Value::Bytes(bytes)
                        if column.character_set() == 63
                            && column.column_type().is_character_type() =>
                    {
                        hex(bytes)
                    }
                    Value::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                    other => other.as_sql(false),
                })
            }))?;
        }
        output = Some(if table.columns.is_empty() {
            Output::Affected(affected)
        } else {
            table.finish()
        });
    }
    output.context("Enter a SQL statement")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localhost_reaches_an_ipv4_only_server() -> Result<()> {
        use std::{net::TcpListener, thread, time::Duration};

        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let uri = format!("user:pass@tcp(localhost:{port})/demo");
        let client = thread::spawn(move || connect(&uri).is_ok());
        for _ in 0..200 {
            if let Ok((stream, _)) = listener.accept() {
                drop(stream);
                client.join().unwrap();
                return Ok(());
            }
            if client.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        bail!("localhost failed to reach the IPv4 listener")
    }

    #[test]
    fn both_connection_formats_decode_the_same_credentials() -> Result<()> {
        let tcp = options("user:p@ss:/%23@tcp(localhost:3309)/my%20db?parseTime=true&tls=true")?;
        let url = options("mysql://user:p%40ss%3A%2F%2523@localhost:3309/my%20db?tls=true")?;
        assert_eq!(tcp, url);
        assert_eq!(tcp.get_pass(), Some("p@ss:/%23"));
        assert_eq!(tcp.get_db_name(), Some("my db"));
        assert_eq!(tcp.get_tcp_port(), 3309);
        assert!(tcp.get_ssl_opts().is_some());
        assert!(options("mysql://localhost")?.get_db_name().is_none());
        assert!(options("mysql://localhost//db").is_err());
        assert!(options("mysql://host/db?tls=invalid").is_err());
        Ok(())
    }
}
