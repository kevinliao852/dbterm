use ratatui::{
    Frame,
    layout::{Constraint::Length, Size},
    style::Stylize,
    text::Line,
};

use super::{ACCENT, BORDER, hints, panel, saturating_u16};

const COLUMNS: [&[(&str, &str)]; 2] = [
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
        ("F1", "Toggle keyboard help"),
        ("Ctrl+L", "Redraw screen"),
        ("Esc", "Quit from workspace"),
        ("Ctrl+C", "Quit from any screen"),
    ],
];

fn lines(width: usize) -> Vec<Line<'static>> {
    let wide = width >= 76;
    let column = if wide { width / 2 - 1 } else { width };
    let [mut left, right] = COLUMNS.map(|entries| {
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
            row.push_span(" ".repeat(column + 2 - row.width()));
            row.spans.extend(other.spans);
        }
    } else {
        left.push(Line::default());
        left.extend(right);
    }
    left
}

pub fn print() {
    println!("Keyboard shortcuts");
    for row in lines(76) {
        println!("{row}");
    }
}

pub fn limit(size: Size) -> usize {
    let width = size.width.saturating_sub(4).min(100);
    lines(usize::from(width))
        .len()
        .saturating_sub(usize::from(size.height.saturating_sub(2)))
}

pub fn draw(frame: &mut Frame, offset: usize) {
    let area = frame.area().centered_horizontally(Length(104));
    let block = panel(" Keyboard shortcuts ".fg(ACCENT).bold().into(), BORDER);
    let inner = block.inner(area);
    let rows = lines(usize::from(inner.width));
    let max = rows.len().saturating_sub(usize::from(inner.height));
    let offset = offset.min(max);
    let mut actions = vec![("Esc", "close")];
    if max > 0 {
        actions.extend([
            ("↑↓", "scroll"),
            ("PgUp/PgDn", "page"),
            ("Home/End", "jump"),
        ]);
    }
    let mut footer = Line::from(" ");
    footer.spans.extend(hints(inner.width, &actions).spans);
    footer.push_span(" ");
    let area = area.centered_vertically(Length(saturating_u16(rows.len() + 2)));
    let mut block = block.title_bottom(footer);
    if max > 0 && inner.width >= 32 {
        block = block.title(Line::from(format!(" {}/{} ", offset + 1, max + 1)).right_aligned());
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    for (line, rect) in rows.into_iter().skip(offset).zip(inner.rows()) {
        frame.render_widget(line, rect);
    }
}
