mod ai;
mod app;
mod config;
mod db;
mod editor;
mod model;
mod ui;
mod worker;

use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use app::{App, Screen};
use crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute,
};

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let path = match args.as_slice() {
        [] => PathBuf::from("~/.dbterm/config.yaml"),
        [option, path] if option == "--config" => PathBuf::from(path),
        [option] if option == "--version" || option == "-V" => {
            println!("dbterm {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        [option] if option == "--help" || option == "-h" => {
            println!(
                "Usage: dbterm [--config PATH]\n\nConnect to MySQL, PostgreSQL, or SQLite.\nDefault connection templates: ~/.dbterm/config.yaml\n"
            );
            ui::help::print();
            return Ok(());
        }
        _ => bail!("Usage: dbterm [--config PATH]"),
    };
    let path = config::resolve(&path)?;
    let log = if env::var_os("DEBUG").is_some_and(|v| !v.is_empty()) {
        Some(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open("debug.log")?,
        )
    } else {
        None
    };
    let mut terminal = ratatui::try_init().context("DBTerm needs an interactive terminal")?;
    let result = run(&mut terminal, &path, log);
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal, path: &Path, mut log: Option<File>) -> Result<()> {
    execute!(io::stdout(), EnableBracketedPaste)?;
    let mut app = App::default();
    match config::load(path) {
        Ok(saved) => app.saved = saved,
        Err(_) => app.error = Some(format!("Could not load {}", path.display())),
    }
    let (requests, replies) = worker::start();
    let mut redraw = true;
    loop {
        if redraw {
            terminal.draw(|frame| ui::draw(frame, &app))?;
            redraw = false;
        }
        if let Some(status) = app.busy {
            match replies.try_recv() {
                Ok(reply) => {
                    if let Some(file) = &mut log {
                        let outcome = if reply.is_ok() { "ok" } else { "error" };
                        writeln!(file, "{} {status} {outcome}", app.engine.label())?;
                    }
                    app.receive(reply);
                    redraw = true;
                    continue;
                }
                Err(TryRecvError::Disconnected) => bail!("Database worker stopped"),
                Err(TryRecvError::Empty) => {}
            }
            if !event::poll(Duration::from_millis(30))? {
                continue;
            }
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Release => continue,
            Event::Key(key)
                if key.code == KeyCode::Char('l') && key.modifiers == KeyModifiers::CONTROL =>
            {
                terminal.clear()?;
            }
            Event::Key(key) => {
                if (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
                    || (key.code == KeyCode::Esc
                        && app.help_scroll.is_none()
                        && (!matches!(app.screen, Screen::Connect(_)) || app.busy.is_some()))
                {
                    return Ok(());
                }
                let size = terminal.size()?;
                if ui::too_small(size) {
                    continue;
                }
                if let Some(request) = app.key(key, size, path) {
                    requests
                        .send(request)
                        .map_err(|_| anyhow::anyhow!("Database worker stopped"))?;
                }
            }
            Event::Paste(text) if !ui::too_small(terminal.size()?) => app.paste(&text),
            Event::Resize(..) => {}
            _ => continue,
        }
        redraw = true;
    }
}
