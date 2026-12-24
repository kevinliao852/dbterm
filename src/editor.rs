use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;

use crate::model::Engine;

const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const ALT: KeyModifiers = KeyModifiers::ALT;
const ALT_CTRL: KeyModifiers = ALT.union(CTRL);

#[derive(Default)]
pub struct Editor {
    text: String,
    cursor: usize,
    cut_text: String,
    cutting: bool,
}

fn word_span<'a>(
    graphemes: impl Iterator<Item = &'a str>,
    is_word: fn(char) -> bool,
) -> Range<usize> {
    let mut span = 0..0;
    for grapheme in graphemes {
        if grapheme == "\n" {
            return if span.end == 0 { 1..1 } else { span };
        }
        if grapheme.starts_with(is_word) {
            span.end += grapheme.len();
        } else if span.is_empty() {
            span.start += grapheme.len();
            span.end = span.start;
        } else {
            break;
        }
    }
    span
}

impl Editor {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            cursor: text.len(),
            ..Self::default()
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
        let mut shown = Self {
            text: self.text.clone(),
            cursor: self.cursor,
            ..Self::default()
        };
        if engine == Engine::Sqlite || self.text == engine.template() {
            return shown;
        }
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
        self.cutting = false;
        let start = self.cursor - bytes;
        self.text.replace_range(start..self.cursor, text);
        self.cursor = start + text.len();
    }

    fn cut(&mut self, range: Range<usize>, consecutive: bool) -> bool {
        if range.is_empty() {
            return false;
        }
        if !consecutive {
            self.cut_text.clear();
        }
        let at = if range.end == self.cursor {
            0
        } else {
            self.cut_text.len()
        };
        self.cut_text.insert_str(at, &self.text[range.clone()]);
        self.cutting = true;
        self.cursor = range.start;
        self.text.drain(range);
        true
    }

    fn transpose(&mut self, end: usize) -> bool {
        let mut pair = self.text[..end].grapheme_indices(true).rev();
        let (Some((_, right)), Some((start, left))) = (pair.next(), pair.next()) else {
            return false;
        };
        if left == "\n" || right == "\n" {
            return false;
        }
        self.cursor = end;
        if left == right {
            return false;
        }
        self.text
            .replace_range(start..end, &format!("{right}{left}"));
        true
    }

    fn change_case(&mut self, range: Range<usize>, capitalize: bool) -> bool {
        self.cursor = range.end;
        let text = &self.text[range.clone()];
        let Some(first) = text.chars().next() else {
            return false;
        };
        let replacement = if capitalize {
            first.to_uppercase().collect::<String>() + &text[first.len_utf8()..].to_lowercase()
        } else {
            text.to_uppercase()
        };
        if replacement == text {
            return false;
        }
        self.cursor = range.start + replacement.len();
        self.text.replace_range(range, &replacement);
        true
    }

    pub fn edit(&mut self, key: KeyEvent) -> bool {
        use KeyCode::{Backspace, Char, Delete, Down, End, Home, Left, Right, Up};
        let consecutive = std::mem::take(&mut self.cutting);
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
        let backward = |is_word| self.cursor - word_span(before.graphemes(true).rev(), is_word).end;
        let forward = || {
            let span = word_span(after.graphemes(true), char::is_alphanumeric);
            self.cursor + span.start..self.cursor + span.end
        };
        match (key.code, key.modifiers) {
            (Char('u'), CTRL) => return self.cut(0..self.text.len(), false),
            (Char('w') | Backspace, CTRL) => {
                let start = backward(|c| !c.is_whitespace());
                return self.cut(start..self.cursor, consecutive);
            }
            (Backspace, ALT) | (Char('h'), ALT_CTRL) => {
                return self.cut(backward(char::is_alphanumeric)..self.cursor, consecutive);
            }
            (Char('d'), ALT) | (Delete, ALT | CTRL) => {
                return self.cut(self.cursor..forward().end, consecutive);
            }
            (Char('k'), CTRL) => return self.cut(self.cursor..end().max(next()), consecutive),
            (Char('y'), CTRL) if !self.cut_text.is_empty() => {
                self.text.insert_str(self.cursor, &self.cut_text);
                self.cursor += self.cut_text.len();
            }
            (Char('t'), CTRL) => return self.transpose(next().min(end())),
            (Char(c @ ('u' | 'c')), ALT) => return self.change_case(forward(), c == 'c'),
            (Char('j'), CTRL) => self.insert("\n"),
            (Char(c), KeyModifiers::NONE | KeyModifiers::SHIFT) if !c.is_control() => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            (Backspace, _) | (Char('h'), CTRL) if self.cursor > 0 => {
                let i = previous();
                self.text.drain(i..self.cursor);
                self.cursor = i;
            }
            (Delete, _) | (Char('d'), CTRL) if !after.is_empty() => {
                self.text.drain(self.cursor..next());
            }
            _ => {
                self.cursor = match (key.code, key.modifiers) {
                    (Left, CTRL) | (Char('b'), ALT) => backward(char::is_alphanumeric),
                    (Right, CTRL) | (Char('f'), ALT) => forward().end,
                    (Left, _) | (Char('h'), ALT) | (Char('b'), CTRL) => previous(),
                    (Right, _) | (Char('l'), ALT) | (Char('f'), CTRL) => next(),
                    (Home, CTRL) | (Char('<'), ALT) => 0,
                    (End, CTRL) | (Char('>'), ALT) => self.text.len(),
                    (Home, _) | (Char('a'), CTRL) => home(),
                    (End, _) | (Char('e'), CTRL) => end(),
                    (Up | Down, _) | (Char('j' | 'k'), ALT) | (Char('p' | 'n'), CTRL) => {
                        let column = self.text[home()..self.cursor].graphemes(true).count();
                        let up = matches!(key.code, Up | Char('k' | 'p'));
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
    fn terminal_shortcuts_edit_at_the_cursor() {
        use KeyCode::{Backspace, Char};
        let ctrl = KeyModifiers::CONTROL;
        let alt = KeyModifiers::ALT;
        for (modifier, code, input, expected) in [
            (ctrl, Char('b'), "a🧑‍💻|", "a|🧑‍💻"),
            (ctrl, Char('f'), "|e\u{301}x", "e\u{301}|x"),
            (ctrl, Char('h'), "a🧑‍💻|z", "a|z"),
            (ctrl, Char('d'), "a|e\u{301}z", "a|z"),
            (ctrl, Char('p'), "甲乙\na|b", "甲|乙\nab"),
            (ctrl, Char('n'), "abc|\n甲", "abc\n甲|"),
            (ctrl, Char('w'), "one\ttwo.  |!", "one\t|!"),
            (ctrl, Char('w'), "one\n|two", "one|two"),
            (ctrl, Char('w'), "one\n  |two", "one\n|two"),
            (ctrl, Backspace, "ab cd. |", "ab |"),
            (ctrl, Char('k'), "a|bc\nde", "a|\nde"),
            (ctrl, Char('k'), "abc|\nde", "abc|de"),
            (ctrl, Char('u'), "a|bc\nde", "|"),
            (ctrl, Char('t'), "a|🧑‍💻b", "🧑‍💻a|b"),
            (ctrl, Char('t'), "a台|\nb", "台a|\nb"),
            (alt, Char('b'), "t.cafe\u{301}, |", "t.|cafe\u{301}, "),
            (alt, Char('f'), "a|.台北_3", "a.台北|_3"),
            (alt, Backspace, "t.first_name, |z", "t.first_|z"),
            (alt | ctrl, Char('h'), "ab cd.|", "ab |"),
            (alt, Char('d'), "a|.bc de", "a| de"),
            (alt, Char('u'), "| groß, x", " GROSS|, x"),
            (alt, Char('c'), "|.hELLo x", ".Hello| x"),
            (alt, Char('u'), "|SELECT a", "SELECT| a"),
            (ctrl, Char('w'), "|abc", "|abc"),
            (ctrl, Char('d'), "abc|", "abc|"),
            (ctrl, Char('k'), "abc|", "abc|"),
            (ctrl, Char('t'), "a\n|b", "a\n|b"),
            (ctrl, Char('y'), "|", "|"),
        ] {
            let text = input.replace('|', "");
            let mut editor = Editor::new(&text);
            editor.cursor = input.find('|').unwrap();
            let key = KeyEvent::new(code, modifier);
            let changed = editor.edit(key);
            let mut actual = editor.text().to_owned();
            actual.insert(editor.cursor(), '|');
            assert_eq!(actual, expected, "{key:?} in {input:?}");
            assert_eq!(changed, editor.text() != text, "{key:?} in {input:?}");
        }
    }

    #[test]
    fn yank_restores_consecutive_cuts_in_the_same_editor() {
        let mut sql = Editor::new("SELECT a, b");
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        sql.edit(ctrl('w'));
        sql.edit(ctrl('w'));
        assert_eq!(sql.text(), "SELECT ");
        assert!(!Editor::default().edit(ctrl('y')));
        assert!(sql.edit(ctrl('y')));
        assert_eq!(sql.text(), "SELECT a, b");
        assert_eq!(sql.cursor(), sql.text().len());
        sql.edit(ctrl('u'));
        sql.edit(ctrl('y'));
        assert_eq!(sql.text(), "SELECT a, b");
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
