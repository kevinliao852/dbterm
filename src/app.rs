mod completion;
pub mod import;

pub use completion::Completion;
use import::{Overlay, Selection};

use std::path::Path;

use anyhow::{Context, Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Size;

use crate::{
    config::{self, Connections},
    editor::Editor,
    model::{Engine, Output, Suggestion},
    ui,
    worker::{Reply, Request},
};

pub struct App {
    pub engine: Engine,
    pub screen: Screen,
    pub help: Option<ui::help::Help>,
    pub busy: Option<&'static str>,
    pub error: Option<String>,
    pub saved: Connections,
}

pub enum Screen {
    Choose,
    Connect(Editor),
    Confirm {
        save: bool,
        template: Option<String>,
    },
    Workspace(Box<Workspace>),
}

#[derive(Default)]
pub struct Workspace {
    pub overlay: Option<Overlay>,
    pub tab: Tab,
    pub sql: Editor,
    pub question: Editor,
    pub suggestion: Option<Suggestion>,
    pub preview_scroll: u16,
    pub sql_output: Option<Output>,
    pub ai_output: Option<Output>,
    pub row: usize,
    pub column: usize,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Sql,
    Ai,
}

impl Default for App {
    fn default() -> Self {
        Self {
            engine: Engine::ALL[0],
            screen: Screen::Choose,
            help: None,
            busy: None,
            error: None,
            saved: Connections::new(),
        }
    }
}

fn edit_line(editor: &mut Editor, key: KeyEvent) {
    if !(key.code == KeyCode::Char('j') && key.modifiers == KeyModifiers::CONTROL) {
        editor.edit(key);
    }
}

impl App {
    pub fn esc_quits(&self) -> bool {
        self.help.is_none()
            && match &self.screen {
                Screen::Connect(_) => self.busy.is_some(),
                Screen::Workspace(w) => w.overlay.is_none(),
                _ => true,
            }
    }

    pub fn key(&mut self, key: KeyEvent, size: Size, path: &Path) -> Option<Request> {
        if key.code == KeyCode::F(1) && key.modifiers.is_empty() {
            let importing = matches!(&self.screen, Screen::Workspace(w) if w.overlay.is_some());
            self.help = self.help.is_none().then(|| ui::help::Help::new(importing));
            return None;
        }
        if let Some(help) = self.help {
            self.help = help.key(key, size);
            return None;
        }
        if self.busy.is_some() {
            return None;
        }
        match self.handle(key, size, path) {
            Ok(Some(request)) => {
                self.error = None;
                self.busy = Some(request.status());
                Some(request)
            }
            Ok(None) => None,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                None
            }
        }
    }

    fn handle(&mut self, key: KeyEvent, size: Size, path: &Path) -> Result<Option<Request>> {
        use KeyCode::{BackTab, Char, Down, Enter, Esc, Tab, Up};
        match &mut self.screen {
            Screen::Choose => {
                let engines = Engine::ALL;
                let index = self.engine as usize;
                match key.code {
                    Up | Char('k') => {
                        self.engine = engines[(index + engines.len() - 1) % engines.len()];
                        return Ok(None);
                    }
                    Down | Char('j') => {
                        self.engine = engines[(index + 1) % engines.len()];
                        return Ok(None);
                    }
                    Char(n @ '1'..='3') => self.engine = engines[n as usize - '1' as usize],
                    Enter => {}
                    _ => return Ok(None),
                }
                self.screen = Screen::Connect(match self.saved.get(&self.engine) {
                    Some(uri) => Editor::saved(self.engine, uri),
                    None => Editor::new(self.engine.template()),
                });
                self.error = None;
            }
            Screen::Connect(editor) => {
                self.error = None;
                match key.code {
                    Esc => self.screen = Screen::Choose,
                    Enter => {
                        let uri = editor.text().trim();
                        ensure!(!uri.is_empty(), "Enter a database URI.");
                        return Ok(Some(Request::Connect(self.engine, uri.to_owned())));
                    }
                    _ => edit_line(editor, key),
                }
            }
            Screen::Confirm { save, template } => {
                self.error = None;
                match key.code {
                    Up | Down | Char('j' | 'k') => {
                        *save = !*save;
                        return Ok(None);
                    }
                    Char('y' | 'Y') => *save = true,
                    Char('n' | 'N') => *save = false,
                    Enter => {}
                    _ => return Ok(None),
                }
                if *save {
                    let uri = template
                        .as_ref()
                        .context("Cannot save these options. Press N to continue.")?;
                    config::save(path, self.engine, uri)
                        .context("Could not save. Press N to continue")?;
                }
                self.screen = Screen::Workspace(Box::default());
            }
            Screen::Workspace(workspace) => {
                if workspace.overlay.is_some() {
                    self.error = None;
                    return workspace.import_key(key, size);
                }
                if key.code == KeyCode::F(2) && key.modifiers.is_empty() {
                    self.error = None;
                    workspace.overlay = Some(Overlay::Sources(Selection::default()));
                    return Ok(None);
                }
                if key.code == Tab
                    && key.modifiers.is_empty()
                    && let Some(completion) = workspace.completion(self.engine)
                {
                    workspace
                        .sql
                        .replace_prefix(completion.prefix_len, completion.keyword);
                    return Ok(None);
                }
                if matches!(key.code, Tab | BackTab) {
                    self.error = None;
                }
                return workspace.key(key, size);
            }
        }
        Ok(None)
    }

    pub fn paste(&mut self, text: &str) {
        if self.busy.is_some() || self.help.is_some() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text: String = text
            .chars()
            .filter(|&c| matches!(c, '\n' | '\t') || !c.is_control())
            .collect();
        match &mut self.screen {
            Screen::Connect(editor) => editor.insert(&text.replace('\n', "")),
            Screen::Workspace(w) if w.overlay.is_some() => {
                self.error = None;
                w.overlay.as_mut().unwrap().paste(&text);
            }
            Screen::Workspace(w) if w.tab == Tab::Sql => w.sql.insert(&text),
            Screen::Workspace(w) => {
                w.question.insert(&text);
                w.clear_preview();
            }
            _ => {}
        }
    }

    pub fn receive(&mut self, result: Result<Reply>) {
        self.busy = None;
        match (&mut self.screen, result) {
            (_, Err(err)) => self.error = Some(format!("{err:#}")),
            (Screen::Connect(editor), Ok(Reply::Connected)) => {
                self.screen = Screen::Confirm {
                    save: false,
                    template: config::template(self.engine, editor.text().trim()),
                };
            }
            (Screen::Workspace(w), Ok(Reply::Preview(source, plan))) => w.preview(source, plan),
            (Screen::Workspace(w), Ok(Reply::Imported)) => w.imported(self.engine),
            (Screen::Workspace(w), Ok(Reply::Output(output))) => {
                match w.tab {
                    Tab::Sql => w.sql_output = Some(output),
                    Tab::Ai => w.ai_output = Some(output),
                }
                w.row = 0;
                w.column = 0;
            }
            (Screen::Workspace(w), Ok(Reply::Suggestion(suggestion))) => {
                w.suggestion = Some(suggestion);
            }
            _ => unreachable!("reply does not match active request"),
        }
    }
}

impl Workspace {
    pub fn output(&self) -> Option<&Output> {
        match self.tab {
            Tab::Sql => self.sql_output.as_ref(),
            Tab::Ai => self.ai_output.as_ref(),
        }
    }

    fn clear_preview(&mut self) {
        self.suggestion = None;
        self.preview_scroll = 0;
        self.ai_output = None;
        self.row = 0;
        self.column = 0;
    }

    fn key(&mut self, key: KeyEvent, size: Size) -> Result<Option<Request>> {
        use KeyCode::{BackTab, Char, Down, Enter, Left, PageDown, PageUp, Right, Up};
        match (key.code, key.modifiers) {
            (KeyCode::Tab | BackTab, _) => {
                self.row = 0;
                self.column = 0;
                self.tab = match self.tab {
                    Tab::Ai => Tab::Sql,
                    Tab::Sql => Tab::Ai,
                };
            }
            (Enter, _) if self.tab == Tab::Sql => {
                ensure!(!self.sql.text().trim().is_empty(), "Enter a SQL statement.");
                return Ok(Some(Request::Sql(self.sql.text().to_owned())));
            }
            (Enter, _) => {
                self.clear_preview();
                let question = self.question.text().trim();
                ensure!(!question.is_empty(), "Enter a question.");
                return Ok(Some(Request::Ask(question.into())));
            }
            (Char('e'), KeyModifiers::CONTROL) if self.tab == Tab::Ai => {
                let suggestion = self
                    .suggestion
                    .as_ref()
                    .context("Generate SQL before executing it.")?;
                return Ok(Some(Request::Reviewed(suggestion.sql.clone())));
            }
            (Down | Up | Char('j' | 'k'), KeyModifiers::ALT) => {
                let limit = ui::preview_limit(size, self);
                let delta = if matches!(key.code, Up | Char('k')) {
                    -1
                } else {
                    1
                };
                self.preview_scroll = self
                    .preview_scroll
                    .min(limit)
                    .saturating_add_signed(delta)
                    .min(limit);
            }
            (PageDown | PageUp, _) | (Right | Left | Char('h' | 'l'), KeyModifiers::ALT) => {
                if let Some(Output::Rows { rows, columns, .. }) = self.output() {
                    let step = ui::page_rows(size, self);
                    match key.code {
                        PageDown => {
                            self.row = (self.row + step).min(rows.len().saturating_sub(step));
                        }
                        PageUp => self.row = self.row.saturating_sub(step),
                        Right | Char('l') => {
                            self.column = (self.column + 1).min(columns.len().saturating_sub(1));
                        }
                        _ => self.column = self.column.saturating_sub(1),
                    }
                }
            }
            _ if self.tab == Tab::Sql => {
                self.sql.edit(key);
            }
            _ => {
                if self.question.edit(key) {
                    self.clear_preview();
                }
            }
        }
        Ok(None)
    }
}
