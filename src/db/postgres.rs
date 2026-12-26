use std::pin::pin;

use anyhow::{Context, Result, bail, ensure};
use bytes::BytesMut;
use futures_util::TryStreamExt;
use postgres_native_tls::MakeTlsConnector;
use tokio::runtime::{Builder, Runtime};
use tokio_postgres::{
    Client, Config, SimpleQueryMessage,
    error::SqlState,
    types::{Format, IsNull, ToSql, Type, to_sql_checked},
};

use super::{CONNECT_TIMEOUT, Output, Table, import::targets};
use crate::{import::Plan, model::Engine};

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
            require_idle(&self.client).await?;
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

    pub(super) fn import(&mut self, plan: &Plan) -> Result<()> {
        self.runtime.block_on(async {
            require_idle(&self.client).await?;
            let tx = self.client.transaction().await?;
            for target in targets(plan, Engine::Postgres, None) {
                if let Some(sql) = &target.create {
                    let exists: bool = tx
                        .query_one(
                            "SELECT pg_catalog.to_regclass($1) IS NOT NULL",
                            &[&target.name],
                        )
                        .await?
                        .get(0);
                    ensure!(!exists, "Table {} already exists", target.name);
                    tx.batch_execute(sql).await?;
                }
                let insert = tx.prepare(&target.insert).await?;
                for (i, row) in target.table.reader().records().enumerate() {
                    let row = row?;
                    let fields = (0..row.len()).map(|j| Field(&row[j]));
                    let count = tx
                        .execute_raw(&insert, fields)
                        .await
                        .with_context(|| target.row_error(i))?;
                    ensure!(count == 1, "{} was skipped", target.row_error(i));
                }
            }
            tx.commit().await?;
            Ok(())
        })
    }
}

async fn require_idle(client: &Client) -> Result<()> {
    // PostgreSQL accepts nested BEGIN but ROLLBACK would discard the user's work.
    match client.batch_execute("SAVEPOINT dbterm_probe").await {
        Ok(()) => {
            client
                .batch_execute("RELEASE SAVEPOINT dbterm_probe")
                .await?;
            bail!("Finish the current transaction first");
        }
        Err(e) if e.code() == Some(&SqlState::NO_ACTIVE_SQL_TRANSACTION) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// Let PostgreSQL parse each bound field according to the destination column type.
#[derive(Debug)]
struct Field<'a>(&'a str);

impl ToSql for Field<'_> {
    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _: &Type) -> Format {
        Format::Text
    }

    fn to_sql(
        &self,
        _: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        if self.0.is_empty() {
            return Ok(IsNull::Yes);
        }
        out.extend_from_slice(self.0.as_bytes());
        Ok(IsNull::No)
    }

    to_sql_checked!();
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
