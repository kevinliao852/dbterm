use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Size;

use super::{Editor, Engine, Output, Request, Tab, Workspace, edit_line};
use crate::{
    config, db,
    import::{self, EXAMPLES, Kind, Mode, Plan, Source},
};

#[derive(Default)]
pub struct Selection {
    pub index: usize,
    pending_g: bool,
}

impl Selection {
    fn motion(&mut self, key: KeyEvent, len: usize, page: usize) {
        use KeyCode::{Char, Down, End, Home, PageDown, PageUp, Up};
        const CTRL: KeyModifiers = KeyModifiers::CONTROL;
        const NONE: KeyModifiers = KeyModifiers::NONE;
        let pending = std::mem::take(&mut self.pending_g);
        let half = (page / 2).max(1);
        self.index = match (key.code, key.modifiers - KeyModifiers::SHIFT) {
            (Char('j') | Down, NONE) => self.index + 1,
            (Char('k') | Up, NONE) => self.index.saturating_sub(1),
            (Char('g'), NONE) if !pending => {
                self.pending_g = true;
                return;
            }
            (Char('g') | Home, NONE) => 0,
            (Char('G') | End, NONE) => len - 1,
            (Char('d'), CTRL) => self.index + half,
            (Char('u'), CTRL) => self.index.saturating_sub(half),
            (Char('f'), CTRL) | (PageDown, _) => self.index + page,
            (Char('b'), CTRL) | (PageUp, _) => self.index.saturating_sub(page),
            _ => self.index,
        }
        .min(len - 1);
    }
}

pub enum Overlay {
    Sources(Selection),
    Path(Editor),
    Review(Box<Review>),
}

pub enum Field {
    Table,
    Column,
}

pub struct Review {
    pub source: Source,
    pub plan: Plan,
    pub table: usize,
    pub column: Selection,
    pub sample: usize,
    pub edit: Option<(Field, Editor)>,
}

impl Workspace {
    pub fn preview(&mut self, source: Source, plan: Plan) {
        self.overlay = Some(Overlay::Review(Box::new(Review {
            source,
            plan,
            table: 0,
            column: Selection::default(),
            sample: 0,
            edit: None,
        })));
    }

    pub fn imported(&mut self, engine: Engine) {
        let Some(Overlay::Review(review)) = self.overlay.take() else {
            unreachable!("import requires review")
        };
        self.tab = Tab::Sql;
        self.clear_preview();
        let tables = review.plan.tables;
        if self.sql.text().is_empty() {
            let table = db::quote(engine, &tables[review.table].name);
            self.sql
                .insert(&format!("SELECT * FROM {table} LIMIT 100;"));
        }
        self.sql_output = Some(Output::Rows {
            columns: vec!["Imported into".into(), "Rows".into()],
            rows: tables
                .into_iter()
                .map(|t| vec![t.name, t.count.to_string()])
                .collect(),
            truncated: false,
        });
    }

    pub fn import_key(&mut self, key: KeyEvent, size: Size) -> Result<Option<Request>> {
        use KeyCode::{Char, Enter, Esc};
        use Overlay::{Path, Review, Sources};
        let page = usize::from(size.height.saturating_sub(7)).max(1);
        match (self.overlay.as_mut().unwrap(), key.code) {
            (Review(review), _) if review.edit.is_some() => review.rename(key)?,
            (Review(_) | Sources(_), Char('q')) | (Sources(_), Esc) => self.overlay = None,
            (Sources(selected), _) => {
                selected.motion(key, EXAMPLES.len() + 1, page);
                match key.code {
                    Char(n @ '1'..='3') => selected.index = n as usize - '1' as usize,
                    Char('i') => selected.index = EXAMPLES.len(),
                    Enter => {}
                    _ => return Ok(None),
                }
                if selected.index < EXAMPLES.len() {
                    return Ok(Some(Request::Preview(Source::Example(selected.index))));
                }
                self.overlay = Some(Path(Editor::default()));
            }
            (Path(_), Esc) => self.overlay = Some(Sources(Selection::default())),
            (Path(editor), Enter) => {
                return Ok(Some(Request::Preview(Source::File(editor.text().into()))));
            }
            (Path(editor), KeyCode::Tab) => complete_path(editor)?,
            (Path(editor), _) => edit_line(editor, key),
            (Review(review), Esc) => {
                self.overlay = Some(match &review.source {
                    Source::Example(index) => Sources(Selection {
                        index: *index,
                        ..Selection::default()
                    }),
                    Source::File(path) => Path(Editor::new(path)),
                });
            }
            (Review(review), Enter) => return Ok(Some(Request::Import(review.plan.clone()))),
            (Review(review), _) => review.key(key, page)?,
        }
        Ok(None)
    }
}

impl Overlay {
    pub fn paste(&mut self, text: &str) {
        let text = text.replace(['\t', '\n'], "");
        match self {
            Self::Sources(_) => *self = Self::Path(Editor::new(&text)),
            Self::Path(editor) => editor.insert(&text),
            Self::Review(review) => {
                if let Some((_, editor)) = &mut review.edit {
                    editor.insert(&text);
                }
            }
        }
    }
}

impl Review {
    fn key(&mut self, key: KeyEvent, page: usize) -> Result<()> {
        use KeyCode::{BackTab, Char, Left, Right, Tab};
        let count = self.plan.tables.len();
        let table = &mut self.plan.tables[self.table];
        self.column.motion(key, table.columns.len(), page);
        if !(key.modifiers - KeyModifiers::SHIFT).is_empty() {
            return Ok(());
        }
        let index = self.column.index;
        let col = &mut table.columns[index];
        match key.code {
            Char('h') | Left => self.sample = self.sample.saturating_sub(1),
            Char('l') | Right => self.sample = (self.sample + 1).min(table.sample.len() - 1),
            Char('0') => self.sample = 0,
            Char('$') => self.sample = table.sample.len() - 1,
            Tab | BackTab => {
                self.table = (self.table + if key.code == Tab { 1 } else { count - 1 }) % count;
                self.column = Selection::default();
                self.sample = 0;
            }
            Char('r') => self.edit = Some((Field::Table, Editor::new(&table.name))),
            _ if matches!(self.source, Source::Example(_)) => {}
            Char('c') => self.edit = Some((Field::Column, Editor::new(&col.name))),
            Char('a') => {
                self.plan.mode = match self.plan.mode {
                    Mode::Create => Mode::Append,
                    Mode::Append => Mode::Create,
                }
            }
            _ if self.plan.mode == Mode::Append => {}
            Char('p') if table.primary_key == Some(index) => table.primary_key = None,
            Char('p') => {
                col.check_key()?;
                table.primary_key = Some(index);
            }
            Char('n' | 't') if table.primary_key == Some(index) => {
                anyhow::bail!("Press p to remove the primary key first");
            }
            Char('n') => col.nullable = !col.nullable,
            Char('t') => {
                col.kind = match col.kind {
                    Kind::Integer => Kind::Real,
                    Kind::Real => Kind::Text,
                    Kind::Text => Kind::Integer,
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn rename(&mut self, key: KeyEvent) -> Result<()> {
        let (field, editor) = self.edit.as_mut().unwrap();
        match key.code {
            KeyCode::Esc => self.edit = None,
            KeyCode::Enter => {
                let name = editor.text().trim();
                import::validate_name(name)?;
                let table = &mut self.plan.tables[self.table];
                match field {
                    Field::Table => name.clone_into(&mut table.name),
                    Field::Column => {
                        let index = self.column.index;
                        let lower = name.to_lowercase();
                        for (i, column) in table.columns.iter().enumerate() {
                            ensure!(
                                i == index || column.name.to_lowercase() != lower,
                                "Duplicate column name"
                            );
                        }
                        name.clone_into(&mut table.columns[index].name);
                    }
                }
                self.edit = None;
            }
            _ => edit_line(editor, key),
        }
        Ok(())
    }
}

fn complete_path(editor: &mut Editor) -> Result<()> {
    let prefix = &editor.text()[..editor.cursor()];
    if prefix == "~" {
        editor.insert("/");
        return Ok(());
    }
    let (directory, part) = prefix.split_at(prefix.rfind('/').map_or(0, |i| i + 1));
    let directory = if directory.is_empty() { "." } else { directory };
    let path = config::resolve(Path::new(directory))?;
    let mut matches = fs::read_dir(path)?.filter_map(|entry| {
        let entry = entry.ok()?;
        let mut name = entry.file_name().into_string().ok()?;
        if !name.starts_with(part)
            || (name.starts_with('.') && !part.starts_with('.'))
            || name.contains(char::is_control)
        {
            return None;
        }
        if entry.path().is_dir() {
            name.push('/');
        }
        Some(name)
    });
    let mut common = matches.next().context("No matching path")?;
    let mut options = vec![common.clone()];
    for name in matches {
        while !name.starts_with(&common) {
            common.pop();
        }
        if options.len() < 4 {
            options.push(name);
        }
    }
    ensure!(
        common.len() > part.len() || options.len() == 1,
        "Matches: {}",
        options.join("  ")
    );
    editor.replace_prefix(part.len(), &common);
    Ok(())
}
