use std::pin::pin;

use anyhow::{Context, Result, bail};
use futures_util::TryStreamExt;
use postgres_native_tls::MakeTlsConnector;
use tokio::runtime::{Builder, Runtime};
use tokio_postgres::{Client, Config, SimpleQueryMessage, error::SqlState};

use super::{CONNECT_TIMEOUT, Output, Table};

pub struct Session {
    runtime: Runtime,
    client: Client,
}

impl Session {
    pub(super) fn connect(uri: &str) -> Result<Self> {
        let mut config: Config = uri.parse()?;
        if config.get_connect_timeout().is_none() {
            config.connect_timeout(CONNECT_TIMEOUT);
        }
        let tls = MakeTlsConnector::new(native_tls::TlsConnector::new()?);
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let (client, connection) = runtime.block_on(config.connect(tls))?;
        runtime.spawn(connection);
        Ok(Self { runtime, client })
    }

    pub(super) fn query(&self, sql: &str) -> Result<Output> {
        self.runtime.block_on(query(&self.client, sql))
    }

    pub(super) fn query_read_only(&mut self, sql: &str) -> Result<Output> {
        self.runtime.block_on(async {
            // PostgreSQL accepts nested BEGIN but ROLLBACK would discard the user's work.
            match self.client.batch_execute("SAVEPOINT dbterm_probe").await {
                Ok(()) => {
                    self.client
                        .batch_execute("RELEASE SAVEPOINT dbterm_probe")
                        .await?;
                    bail!("Finish the current transaction before running generated SQL");
                }
                Err(e) if e.code() == Some(&SqlState::NO_ACTIVE_SQL_TRANSACTION) => {}
                Err(e) => return Err(e.into()),
            }
            let tx = self
                .client
                .build_transaction()
                .read_only(true)
                .start()
                .await?;
            let result = query(tx.client(), sql).await;
            tx.rollback().await?;
            result
        })
    }
}

async fn query(client: &Client, sql: &str) -> Result<Output> {
    let mut messages = pin!(client.simple_query_raw(sql).await?);
    let mut table = None;
    let mut output = None;
    while let Some(message) = messages.try_next().await? {
        match message {
            SimpleQueryMessage::RowDescription(cols) => {
                table = Some(Table::new(
                    cols.iter().map(|c| c.name().to_owned()).collect(),
                ));
            }
            SimpleQueryMessage::Row(row) => {
                let table = table
                    .as_mut()
                    .context("Missing PostgreSQL column metadata")?;
                table.push(
                    (0..row.len()).map(|i| Ok(row.try_get(i)?.unwrap_or("NULL").to_owned())),
                )?;
            }
            SimpleQueryMessage::CommandComplete(count) => {
                output = Some(table.take().map_or(Output::Affected(count), Table::finish));
            }
            _ => bail!("Unexpected PostgreSQL result"),
        }
    }
    output.context("Enter a SQL statement")
}
