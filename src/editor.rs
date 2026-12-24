use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;

use crate::model::Engine;

#[derive(Default, Clone)]
pub struct Editor {
    text: String,
    cursor: usize,
}

impl Editor {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            cursor: text.len(),
        }
    }

    pub fn saved(engine: Engine, uri: &str) -> Self {
        let mut editor = Self::new(uri);
        if engine != Engine::Sqlite
            && let Some(at) = uri.rfind('@')
        {
            editor.cursor = at;
            if !uri[..at].ends_with(':') {
                editor.insert(":");
            }
        }
        editor
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn masked(&self, engine: Engine) -> Self {
        if engine == Engine::Sqlite || self.text == engine.template() {
            return self.clone();
        }
        let mut shown = self.clone();
        let start = ["mysql://", "postgres://", "postgresql://"]
            .into_iter()
            .find(|scheme| self.text.starts_with(scheme))
            .map_or(0, str::len);
        if start == 0 && engine == Engine::Postgres && self.text.contains('=') {
            shown.mask(0, self.text.len());
            return shown;
        }
        let address = &self.text[start..];
        let end = address.rfind('@').unwrap_or(address.len());
        if let Some(colon) = address[..end].find(':') {
            shown.mask(start + colon + 1, start + end);
        }
        if let Some((_, options)) = shown.text.split_once('?')
            && !matches!(
                options,
                "sslmode=disable" | "sslmode=prefer" | "sslmode=require" | "tls=true"
            )
        {
            shown.mask(shown.text.len() - options.len(), shown.text.len());
        }
        shown
    }

    fn mask(&mut self, start: usize, end: usize) {
        let replacement = "•".repeat(self.text[start..end].chars().count());
        if self.cursor > start {
            self.cursor = start
                + self.text[start..self.cursor.min(end)].chars().count() * '•'.len_utf8()
                + self.cursor.saturating_sub(end);
        }
        self.text.replace_range(start..end, &replacement);
    }

    pub fn insert(&mut self, text: &str) {
        self.replace_prefix(0, text);
    }

    pub fn replace_prefix(&mut self, bytes: usize, text: &str) {
        let start = self.cursor - bytes;
        self.text.replace_range(start..self.cursor, text);
        self.cursor = start + text.len();
    }

    pub fn edit(&mut self, key: KeyEvent) -> bool {
        use KeyCode::{Backspace, Char, Delete, Down, End, Home, Left, Right, Up};
        let before = &self.text[..self.cursor];
        let after = &self.text[self.cursor..];
        let previous = || {
            before
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let next = || self.cursor + after.graphemes(true).next().map_or(0, str::len);
        let home = || before.rfind('\n').map_or(0, |i| i + 1);
        let end = || self.cursor + after.find('\n').unwrap_or(after.len());
        match (key.code, key.modifiers) {
            (Char('u'), KeyModifiers::CONTROL) if !self.text.is_empty() => *self = Self::default(),
            (Char('j'), KeyModifiers::CONTROL) => self.insert("\n"),
            (Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) if !c.is_control() => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            (Backspace, _) if self.cursor > 0 => {
                let i = previous();
                self.text.drain(i..self.cursor);
                self.cursor = i;
            }
            (Delete, _) if !after.is_empty() => {
                self.text.drain(self.cursor..next());
            }
            _ => {
                self.cursor = match (key.code, key.modifiers) {
                    (Left, _) | (Char('h'), KeyModifiers::ALT) => previous(),
                    (Right, _) | (Char('l'), KeyModifiers::ALT) => next(),
                    (Home, _) | (Char('a'), KeyModifiers::CONTROL) => home(),
                    (End, _) | (Char('e'), KeyModifiers::CONTROL) => end(),
                    (Up | Down, _) | (Char('j' | 'k'), KeyModifiers::ALT) => {
                        let column = self.text[home()..self.cursor].graphemes(true).count();
                        let up = matches!(key.code, Up | Char('k'));
                        let line = if up && home() > 0 {
                            let prefix = &self.text[..home() - 1];
                            prefix.rfind('\n').map_or(0, |i| i + 1)
                        } else if !up && end() < self.text.len() {
                            end() + 1
                        } else {
                            return false;
                        };
                        line + self.text[line..]
                            .split('\n')
                            .next()
                            .unwrap_or_default()
                            .graphemes(true)
                            .take(column)
                            .map(str::len)
                            .sum::<usize>()
                    }
                    _ => return false,
                };
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_w_removes_the_previous_field_and_trailing_spaces() {
        let mut editor = Editor::new("SELECT u.姓_名,  2");
        editor.edit(KeyCode::Left.into());
        assert!(editor.edit(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL)));
        assert_eq!(editor.text(), "SELECT 2");
        assert_eq!(editor.cursor(), "SELECT ".len());
    }

    #[test]
    fn moves_and_deletes_whole_graphemes_between_lines() {
        let mut editor = Editor::new("評分\na\u{301}🧑‍💻");
        for key in [
            KeyCode::Left,
            KeyCode::Up,
            KeyCode::Delete,
            KeyCode::Down,
            KeyCode::Backspace,
        ] {
            editor.edit(KeyEvent::new(key, KeyModifiers::NONE));
        }
        assert_eq!(editor.text(), "評\n🧑‍💻");
        assert_eq!(editor.cursor(), "評\n".len());
    }

    #[test]
    fn reopens_saved_templates_at_the_password_field() {
        let mut pg = Editor::saved(Engine::Postgres, "postgres://user@host/demo");
        pg.insert("secret");
        assert_eq!(pg.text(), "postgres://user:secret@host/demo");
        let mut mysql = Editor::saved(Engine::MySql, "user:@tcp(host)/demo");
        mysql.insert("a://secret");
        assert_eq!(mysql.text(), "user:a://secret@tcp(host)/demo");
        assert!(!mysql.masked(Engine::MySql).text().contains("secret"));
    }

    #[test]
    fn masks_credentials_and_keeps_a_valid_cursor() {
        let mut editor = Editor::new("mysql://user:音@密@host/db?password=secret");
        editor.cursor = "mysql://user:音".len();
        let shown = editor.masked(Engine::MySql);
        assert_eq!(&shown.text()[..shown.cursor()], "mysql://user:•");
        assert!(shown.text().starts_with("mysql://user:•••@host/db?"));
        assert!(!shown.text().contains("secret"));
    }

    #[test]
    fn supports_alt_hjkl_motion() {
        let mut editor = Editor::new("ab\ncd");
        editor.edit(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::ALT));
        assert_eq!(editor.cursor(), 4);
        editor.edit(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::ALT));
        assert_eq!(editor.cursor(), 1);
        editor.edit(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::ALT));
        assert_eq!(editor.cursor(), 2);
        editor.edit(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT));
        assert_eq!(editor.cursor(), 5);
    }
}
