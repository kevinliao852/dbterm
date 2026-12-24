use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint::Length, Rect, Size},
    style::Stylize,
    text::Line,
    widgets::Block,
};

use super::{ACCENT, BORDER, hints, panel, saturating_u16};

type Columns = [&'static [(&'static str, &'static str)]; 2];

const SHORTCUTS: Columns = [
    &[
        ("", "Edit text"),
        ("Ctrl+W", "Cut back to whitespace"),
        ("Alt+Backspace", "Cut back one word"),
        ("Alt+D/Del", "Cut forward one word"),
        ("Ctrl+Delete", "Cut forward one word"),
        ("Ctrl+K", "Cut to end of line"),
        ("Ctrl+U", "Cut entire input"),
        ("Ctrl+Y", "Paste last cut"),
        ("Ctrl+H/D", "Backspace / Delete"),
        ("Ctrl+T", "Swap characters"),
        ("Alt+U/C", "Uppercase/capitalize"),
        ("", "Move the cursor"),
        ("Ctrl+B/F", "Character left/right"),
        ("Ctrl+P/N", "Line up/down"),
        ("Alt+B/F", "Word back/forward"),
        ("Ctrl+←/→", "Word back/forward"),
        ("Ctrl+A, Home", "Start of line"),
        ("End", "End of line"),
        ("Ctrl+E", "Line end in SQL or URI"),
        ("Ctrl+Home/End", "Start/end of input"),
        ("Alt+<, Alt+>", "Start/end of input"),
    ],
    &[
        ("", "SQL and Ask AI"),
        ("Enter", "Run SQL or ask AI"),
        ("Ctrl+J", "Insert newline"),
        ("Ctrl+E", "Run reviewed AI query"),
        ("Tab", "Complete or switch tab"),
        ("Shift+Tab", "Switch tabs"),
        ("PgUp/PgDn", "Page through rows"),
        ("Alt+←/→", "Columns, also Alt+H/L"),
        ("Alt+↑/↓", "Preview, also Alt+K/J"),
        ("", "Connect"),
        ("1/2/3", "Select database engine"),
        ("↑/↓", "Move selection"),
        ("Enter", "Select or connect"),
        ("Y/N", "Save or skip"),
        ("Esc", "Back from URI editor"),
        ("", "Session"),
        ("F1, F2", "Help, import CSV"),
        ("Ctrl+L", "Redraw screen"),
        ("Esc", "Quit from workspace"),
        ("Ctrl+C", "Quit from any screen"),
    ],
];

const IMPORT: Columns = [
    &[
        ("", "Import CSV"),
        ("1/2/3", "Preview dataset"),
        ("i", "Enter a file path"),
        ("Tab", "Complete path"),
        ("Enter", "Preview file"),
        ("CSV", "UTF-8 with header"),
        ("Limit", "16 MiB, 256 columns"),
        ("", "Review"),
        ("j/k, ↓/↑", "Move by column"),
        ("gg/G", "First/last column"),
        ("Ctrl+U/D", "Half page up/down"),
        ("Ctrl+B/F", "Page up/down"),
        ("h/l, ←/→", "Previous/next sample"),
        ("0/$", "First/last sample"),
        ("Tab/Shift+Tab", "Next/previous table"),
        ("r", "Rename target table"),
        ("Enter", "Import all tables"),
        ("Esc", "Back one step"),
        ("q", "Close outside editors"),
    ],
    &[
        ("", "Local CSV schema"),
        ("c", "Rename column"),
        ("t", "Cycle Int, Real, Text"),
        ("n", "Toggle nullable (?)"),
        ("p", "Set/clear integer key"),
        ("a", "Switch create/append"),
        ("Create", "New tables only"),
        ("Append", "Match column names"),
        ("MySQL append", "Requires InnoDB"),
        ("Empty field", "Imports as NULL"),
        ("", "Edit a path or name"),
        ("Ctrl+U", "Clear input"),
        ("Ctrl+W", "Cut word"),
        ("Ctrl+Y", "Paste last cut"),
        ("Alt+B/F", "Move by word"),
        ("Enter", "Accept"),
        ("Esc", "Cancel"),
    ],
];

const NAVIGATION: Columns = [
    &[
        ("hjkl, arrows", "Move the cursor"),
        ("w/b/e", "Next/prev/end of word"),
        ("0/$", "Start/end of line"),
        ("^", "First nonblank"),
        ("H/M/L", "Top/middle/bottom"),
    ],
    &[
        ("gg/G", "Top/end, like Home/End"),
        ("Ctrl+Y/E", "Scroll one line"),
        ("Ctrl+U/D", "Half page up/down"),
        ("Ctrl+B/F", "Page up/down (PgUp/Dn)"),
        ("q, Esc, F1", "Close help"),
    ],
];

fn lines(columns: Columns, width: usize) -> Vec<Line<'static>> {
    let wide = width >= 76;
    let column = if wide { width / 2 - 1 } else { width };
    let [mut left, right] = columns.map(|entries| {
        let mut rows = Vec::new();
        for &(key, action) in entries {
            if key.is_empty() {
                if !rows.is_empty() {
                    rows.push(Line::default());
                }
                rows.push(Line::from(action.bold().underlined()));
            } else if 14 + action.len() <= column {
                rows.push(Line::from(vec![
                    format!("{key:<14}").fg(ACCENT),
                    action.into(),
                ]));
            } else {
                rows.push(Line::from(key.fg(ACCENT).bold()));
                rows.push(Line::from(format!("  {action}")));
            }
        }
        rows
    });
    if wide {
        left.resize_with(left.len().max(right.len()), Line::default);
        for (row, other) in left.iter_mut().zip(right) {
            if !other.spans.is_empty() {
                row.push_span(" ".repeat(column + 2 - row.width()));
                row.spans.extend(other.spans);
            }
        }
    } else {
        left.push(Line::default());
        left.extend(right);
    }
    left
}

pub fn print() {
    for (title, columns) in [
        ("Keyboard shortcuts", SHORTCUTS),
        ("\nInside F1 help", NAVIGATION),
        ("\nInside F2 import", IMPORT),
    ] {
        println!("{title}");
        for row in lines(columns, 76) {
            println!("{row}");
        }
    }
}

fn layout(area: Rect, importing: bool) -> (Rect, Block<'static>, Vec<Line<'static>>) {
    let area = area.centered_horizontally(Length(104));
    let block = panel(" Keyboard shortcuts ".fg(ACCENT).bold().into(), BORDER);
    let rows = lines(
        if importing { IMPORT } else { SHORTCUTS },
        usize::from(block.inner(area).width),
    );
    let area = area.centered_vertically(Length(saturating_u16(rows.len() + 2)));
    (area, block, rows)
}

#[derive(Clone, Copy, Default)]
pub struct Help {
    importing: bool,
    row: usize,
    column: usize,
    top: usize,
    pending_g: bool,
}

impl Help {
    pub fn new(importing: bool) -> Self {
        Self {
            importing,
            ..Self::default()
        }
    }

    fn fit(&mut self, rows: &[Line], height: usize) {
        self.row = self.row.min(rows.len() - 1);
        self.top = self.top.clamp(
            (self.row + 1).saturating_sub(height),
            self.row.min(rows.len() - height),
        );
    }

    fn page(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta);
        self.row = self.row.saturating_add_signed(delta);
    }

    fn jump(&mut self, rows: &[Line], row: usize) {
        self.row = row;
        let text = rows[row].to_string();
        self.column = text.chars().take_while(|c| c.is_whitespace()).count();
    }

    pub fn key(mut self, key: KeyEvent, size: Size) -> Option<Self> {
        use KeyCode::{Char, Down, End, Esc, Home, Left, PageDown, PageUp, Right, Up};
        const CTRL: KeyModifiers = KeyModifiers::CONTROL;
        const NONE: KeyModifiers = KeyModifiers::NONE;

        let (area, block, rows) = layout(size.into(), self.importing);
        let height = usize::from(block.inner(area).height);
        self.fit(&rows, height);
        let end = rows[self.row].width().saturating_sub(1);
        let col = self.column.min(end);
        let page = isize::try_from(height).unwrap();
        let pending_g = std::mem::take(&mut self.pending_g);
        let mods = match key.code {
            Char('G' | 'H' | 'M' | 'L' | '^' | '$') => key.modifiers - KeyModifiers::SHIFT,
            _ => key.modifiers,
        };
        match (mods, key.code) {
            (NONE, Esc | Char('q')) => return None,
            (NONE, Left | Char('h')) => self.column = col.saturating_sub(1),
            (NONE, Right | Char('l')) => self.column = (col + 1).min(end),
            (NONE, Down | Char('j')) => self.row += 1,
            (NONE, Up | Char('k')) => self.row = self.row.saturating_sub(1),
            (NONE, Char('0')) => self.column = 0,
            (NONE, Char('$')) => self.column = end,
            (NONE, Char(c @ ('w' | 'b' | 'e'))) => {
                (self.row, self.column) = word(&rows, (self.row, col), c);
            }
            (NONE, Char('g')) if !pending_g => self.pending_g = true,
            (NONE, Home | Char('g')) => self.jump(&rows, 0),
            (NONE, End | Char('G')) => self.jump(&rows, rows.len() - 1),
            (NONE, Char('H')) => self.jump(&rows, self.top),
            (NONE, Char('M')) => self.jump(&rows, self.top + (height - 1) / 2),
            (NONE, Char('L')) => self.jump(&rows, self.top + height - 1),
            (NONE, Char('^')) => self.jump(&rows, self.row),
            (CTRL, Char('d')) => self.page(page / 2),
            (CTRL, Char('u')) => self.page(-page / 2),
            (NONE, PageDown) | (CTRL, Char('f')) => self.page(page - 1),
            (NONE, PageUp) | (CTRL, Char('b')) => self.page(1 - page),
            (CTRL, Char('e')) => {
                self.top = (self.top + 1).min(rows.len() - height);
                self.row = self.row.max(self.top);
            }
            (CTRL, Char('y')) => {
                self.top = self.top.saturating_sub(1);
                self.row = self.row.min(self.top + height - 1);
            }
            _ => {}
        }
        self.fit(&rows, height);
        Some(self)
    }
}

fn word(rows: &[Line], cursor: (usize, usize), motion: char) -> (usize, usize) {
    let class = |c: &char| (!c.is_whitespace()).then_some(c.is_alphanumeric() || *c == '_');
    let mut previous = (0, 0);
    for (row, line) in rows.iter().enumerate() {
        if line.spans.is_empty() {
            match motion {
                'w' if row > cursor.0 => return (row, 0),
                'b' if row < cursor.0 => previous = (row, 0),
                _ => {}
            }
        }
        let chars = line.to_string().chars().collect::<Vec<_>>();
        let mut column = 0;
        for run in chars.chunk_by(|a, b| class(a) == class(b)) {
            let start = (row, column);
            column += run.len();
            if run[0].is_whitespace() {
                continue;
            }
            let end = (row, column - 1);
            match motion {
                'b' if start >= cursor => return previous,
                'w' if start > cursor => return start,
                'e' if end > cursor => return end,
                _ => previous = if motion == 'b' { start } else { end },
            }
        }
    }
    previous
}

pub fn draw(frame: &mut Frame, mut help: Help) {
    let (area, block, rows) = layout(frame.area(), help.importing);
    let inner = block.inner(area);
    let height = usize::from(inner.height);
    help.fit(&rows, height);
    let max = rows.len() - height;
    let offset = help.top;
    let mut actions = vec![("Esc/q", "close"), ("hjkl", "move"), ("gg/G", "top/end")];
    if max > 0 {
        actions.extend([
            ("Ctrl+U/D", "half page"),
            ("Ctrl+B/F", "page"),
            ("Ctrl+Y/E", "scroll"),
        ]);
    } else {
        actions.extend([("w/b/e", "word"), ("0/$", "line"), ("H/M/L", "screen")]);
    }
    let mut footer = Line::from(" ");
    footer.spans.extend(hints(inner.width, &actions).spans);
    footer.push_span(" ");
    let mut block = block.title_bottom(footer);
    if max > 0 && inner.width >= 32 {
        block = block.title(Line::from(format!(" {}/{} ", offset + 1, max + 1)).right_aligned());
    }
    frame.render_widget(block, area);
    let column = help.column.min(rows[help.row].width().saturating_sub(1));
    frame.set_cursor_position((
        inner.x + saturating_u16(column),
        inner.y + saturating_u16(help.row - offset),
    ));
    for (line, rect) in rows.into_iter().skip(offset).zip(inner.rows()) {
        frame.render_widget(line, rect);
    }
}
