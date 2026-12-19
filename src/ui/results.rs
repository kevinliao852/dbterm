use ratatui::{
    Frame,
    layout::{Constraint::Length, Rect},
    style::{Color, Stylize},
    text::Line,
    widgets::{Borders, Paragraph, Row, Table, Wrap},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{ACCENT, BORDER, hints, panel};
use crate::{
    app::{App, Tab, Workspace},
    model::Output,
};

pub(super) fn draw(frame: &mut Frame, area: Rect, app: &App, workspace: &Workspace) {
    let block = panel(Line::from(" Results ".bold()), BORDER);
    let block = if area.height < 4 {
        block.borders(Borders::TOP | Borders::LEFT | Borders::RIGHT)
    } else {
        block
    };
    let inner = block.inner(area);
    if let Some(error) = &app.error {
        frame.render_widget(block.border_style(Color::Red), area);
        frame.render_widget(
            Paragraph::new(error.as_str())
                .red()
                .wrap(Wrap { trim: false }),
            inner,
        );
        return;
    }
    if let Some(status) = app.busy {
        frame.render_widget(block, area);
        frame.render_widget(status.fg(ACCENT), inner);
        return;
    }
    let Some(output) = workspace.output() else {
        let hint = match (workspace.tab, &workspace.suggestion) {
            (Tab::Sql, _) => "Run a query to see results here.",
            (Tab::Ai, None) => "Ask a question to generate SQL for review.",
            (Tab::Ai, Some(_)) => "Review SQL before running it with Ctrl+E.",
        };
        frame.render_widget(block, area);
        frame.render_widget(Paragraph::new(hint).dim().wrap(Wrap { trim: true }), inner);
        return;
    };
    match output {
        Output::Affected(count) => {
            frame.render_widget(block, area);
            frame.render_widget(
                format!("{} affected", row_count(*count)).green().bold(),
                inner,
            );
        }
        Output::Rows {
            columns,
            rows,
            truncated,
        } => {
            let start = workspace.column.min(columns.len());
            let end = (start + (inner.width as usize / 10).max(1)).min(columns.len());
            let top = workspace.row.min(rows.len());
            let bottom = (top + inner.height.saturating_sub(1) as usize).min(rows.len());

            let mut status = row_count(rows.len() as u64);
            if *truncated {
                status = format!("Truncated · {status}");
            }
            if top > 0 {
                status.push_str(&format!("  {}–{}", top + 1, bottom));
            }
            let mut keys = Vec::new();
            if bottom < rows.len() || top > 0 {
                keys.push(("PgUp/Dn", "rows"));
            }
            if end < columns.len() || start > 0 {
                keys.push(("Alt+←→/hl", "columns"));
            }
            let mut block = block.title(format!(" {status} ").green());
            if area.height >= 4 && !keys.is_empty() {
                let mut help = hints(inner.width, &keys);
                help.spans.insert(0, " ".into());
                help.push_span(" ");
                block = block.title_bottom(help.right_aligned());
            }
            frame.render_widget(block, area);

            if start < end {
                let table = table(columns, &rows[top..bottom], start..end, inner.width);
                frame.render_widget(table, inner);
            }
        }
    }
}

fn table(
    columns: &[String],
    rows: &[Vec<String>],
    range: std::ops::Range<usize>,
    width: u16,
) -> Table<'static> {
    let gap = 2;
    let mut widths = vec![4; range.len()];
    for row in std::iter::once(columns).chain(rows.iter().map(Vec::as_slice)) {
        for (s, w) in row[range.clone()].iter().zip(&mut widths) {
            let n = s
                .graphemes(true)
                .take(width as usize)
                .map(str::width)
                .sum::<usize>();
            *w = (*w).max(n.min(width as usize) as u16);
        }
    }
    let mut narrowest_first: Vec<_> = (0..widths.len()).collect();
    narrowest_first.sort_by_key(|&i| widths[i]);
    let mut available = width - gap * (widths.len() - 1) as u16;
    for (n, i) in narrowest_first.into_iter().enumerate() {
        widths[i] = widths[i].min(available / (widths.len() - n) as u16);
        available -= widths[i];
    }
    let render = |row: &[String]| {
        let cells = row[range.clone()].iter().zip(&widths);
        Row::new(cells.map(|(s, &w)| cell(s, w)))
    };
    let header = render(columns).bold().fg(ACCENT);
    let data = rows.iter().map(|row| render(row));
    Table::new(data, widths.iter().copied().map(Length))
        .column_spacing(gap)
        .header(header)
}

fn row_count(n: u64) -> String {
    if n == 1 {
        "1 row".to_owned()
    } else {
        format!("{n} rows")
    }
}

fn cell(value: &str, width: u16) -> String {
    let mut visible = String::new();
    let mut used = 0;
    let mut last = 0;
    for g in value.graphemes(true) {
        let g = match g {
            "\n" | "\r\n" | "\r" => "↵",
            "\t" => " ",
            _ => g,
        };
        let cells = g.width();
        if used + cells > width as usize {
            if used == width as usize {
                visible.truncate(last);
            }
            visible.push('…');
            break;
        }
        last = visible.len();
        visible.push_str(g);
        used += cells;
    }
    visible
}
