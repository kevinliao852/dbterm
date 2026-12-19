use std::ops::ControlFlow;

use anyhow::{Context, Result, bail, ensure};
use sqlparser::{
    ast::{BinaryOperator, Expr, Query, Select, Statement, Visit, Visitor},
    dialect::{Dialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect},
    keywords::Keyword,
    parser::Parser,
    tokenizer::Token,
};

use crate::model::Engine;

pub fn validate(engine: Engine, sql: &str) -> Result<()> {
    let dialect: &dyn Dialect = match engine {
        Engine::MySql => &MySqlDialect {},
        Engine::Postgres => &PostgreSqlDialect {},
        Engine::Sqlite => &SQLiteDialect {},
    };
    ensure!(
        !sql.contains("/*!") && !sql.contains("/*M!") && !sql.contains("/*m!"),
        "Generated SQL blocked. Executable comments are not allowed."
    );
    let mut parser = Parser::new(dialect)
        .try_with_sql(sql)
        .context("Cannot parse generated SQL")?;
    ensure!(
        parser
            .peek_one_of_keywords(&[Keyword::SELECT, Keyword::WITH, Keyword::EXPLAIN])
            .is_some(),
        "Generated SQL must start with SELECT, WITH, or EXPLAIN."
    );
    let statement = parser
        .parse_statement()
        .context("Cannot parse generated SQL")?;
    ensure!(
        matches!(
            parser.peek_tokens(),
            [Token::EOF, _] | [Token::SemiColon, Token::EOF]
        ),
        "Generated SQL must contain a single statement."
    );
    if let ControlFlow::Break(reason) = statement.visit(&mut ReadOnly) {
        bail!("Generated SQL blocked. {reason}");
    }
    Ok(())
}

struct ReadOnly;

impl Visitor for ReadOnly {
    type Break = &'static str;

    fn pre_visit_statement(&mut self, statement: &Statement) -> ControlFlow<Self::Break> {
        match statement {
            Statement::Query(_) | Statement::Explain { .. } => ControlFlow::Continue(()),
            _ => ControlFlow::Break("Only read-only queries are allowed."),
        }
    }

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<Self::Break> {
        if !query.locks.is_empty() {
            return ControlFlow::Break("Row locks are not allowed.");
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> ControlFlow<Self::Break> {
        if select.into.is_some() {
            return ControlFlow::Break("SELECT INTO is not allowed.");
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<Self::Break> {
        if matches!(
            expr,
            Expr::BinaryOp {
                op: BinaryOperator::Assignment,
                ..
            }
        ) {
            return ControlFlow::Break("Variable assignments are not allowed.");
        }
        ControlFlow::Continue(())
    }
}
