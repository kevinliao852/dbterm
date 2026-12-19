use std::{sync::mpsc, thread};

use anyhow::{Context, Result};

use crate::{
    ai,
    db::Session,
    model::{Engine, Output, Suggestion},
};

pub enum Request {
    Connect(Engine, String),
    Sql(String),
    Ask(String),
    Reviewed(String),
}

impl Request {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Connect(..) => "Connecting…",
            Self::Ask(_) => "Generating SQL…",
            Self::Sql(_) | Self::Reviewed(_) => "Running query…",
        }
    }
}

pub enum Reply {
    Connected,
    Output(Output),
    Suggestion(Suggestion),
}

pub fn start() -> (mpsc::Sender<Request>, mpsc::Receiver<Result<Reply>>) {
    let (requests, inbox) = mpsc::channel();
    let (results, replies) = mpsc::channel();
    thread::spawn(move || {
        let mut connection = None;
        for request in inbox {
            if results.send(run(&mut connection, request)).is_err() {
                break;
            }
        }
    });
    (requests, replies)
}

fn run(connection: &mut Option<(Engine, Session)>, request: Request) -> Result<Reply> {
    if let Request::Connect(engine, uri) = request {
        let session = Session::connect(engine, &uri).context("Could not connect")?;
        *connection = Some((engine, session));
        return Ok(Reply::Connected);
    }
    let (engine, session) = connection.as_mut().context("No database connection")?;
    match request {
        Request::Ask(question) => {
            let schema = session.schema().context("Could not read database schema")?;
            Ok(Reply::Suggestion(ai::generate(
                *engine, &schema, &question,
            )?))
        }
        Request::Sql(sql) => session.query(&sql).map(Reply::Output),
        Request::Reviewed(sql) => {
            ai::validate(*engine, &sql)?;
            session.query_read_only(&sql).map(Reply::Output)
        }
        Request::Connect(..) => unreachable!(),
    }
}
