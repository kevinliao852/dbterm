use std::fmt::Write;

use ratatui::{
    Frame,
    layout::{
        Constraint::{Length, Min},
        Layout, Rect,
    },
    style::Stylize,
    text::Line,
    widgets::{Paragraph, Row, Table, Wrap},
};

use super::{ACCENT, BORDER, draw_status, hints, menu_line, panel, results::cell, text};
use crate::{
    app::{
        App,
        import::{Field, Overlay, Review},
    },
    import::{EXAMPLES, Kind, Mode, Source},
};

pub(super) fn draw(frame: &mut Frame, app: &App, overlay: &Overlay) {
    let (title, width, height) = match overlay {
        Overlay::Sources(_) => ("Import CSV", 62, 11),
        Overlay::Path(_) => ("CSV file", 80, 11),
        Overlay::Review(_) => ("Review CSV", 100, frame.area().height),
    };
    let area = frame.area().centered(Length(width), Length(height));
    let block = panel(format!(" {title} ").fg(ACCENT).bold().into(), BORDER)
        .title(Line::from(format!(" {} ", app.engine.label())).right_aligned());
    let [body, status, help] =
        Layout::vertical([Min(1), Length(2), Length(1)]).areas(block.inner(area));
    frame.render_widget(block, area);
    let preview_keys = |action, motion| {
        vec![
            ("Enter", "preview"),
            ("F1", "help"),
            action,
            motion,
            ("Esc", "back"),
        ]
    };
    let keys = match overlay {
        Overlay::Sources(selected) => {
            let choices = EXAMPLES.iter().map(|e| e.title).chain(["Local CSV path"]);
            let items = "123i".chars().zip(choices).enumerate();
            for ((i, (key, label)), row) in items.zip(body.rows()) {
                frame.render_widget(menu_line(key, label.into(), i == selected.index), row);
            }
            let prompt = EXAMPLES
                .get(selected.index)
                .map_or("Type or paste a CSV path.", |e| e.question);
            hint(frame, status, prompt);
            preview_keys(("i", "file"), ("j/k", "move"))
        }
        Overlay::Path(editor) => {
            let [label, input, hint] = Layout::vertical([Length(1), Length(3), Min(0)]).areas(body);
            frame.render_widget("Local path".bold(), label);
            let block = panel(Line::default(), ACCENT);
            let inner = block.inner(input);
            frame.render_widget(block, input);
            text::editor(frame, inner, editor, "~/data.csv", None);
            frame.render_widget("UTF-8 · header · 16 MiB".dim(), hint);
            frame.render_widget("Tab completes paths".dim(), status);
            preview_keys(("Tab", "path"), ("Ctrl+U", "clear"))
        }
        Overlay::Review(review) => {
            schema(frame, body, review);
            review_keys(frame, status, review)
        }
    };
    frame.render_widget(hints(help.width, &keys), help);
    draw_status(frame, status, app, Wrap { trim: false });
}

fn hint(frame: &mut Frame, area: Rect, text: &str) {
    let paragraph = Paragraph::new(text).dim().wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn review_keys(
    frame: &mut Frame,
    area: Rect,
    review: &Review,
) -> Vec<(&'static str, &'static str)> {
    if let Some((field, editor)) = &review.edit {
        let [label, input] = Layout::vertical([Length(1), Length(1)]).areas(area);
        let title = match field {
            Field::Table => "Table name",
            Field::Column => "Column name",
        };
        frame.render_widget(title.fg(ACCENT), label);
        text::editor(frame, input, editor, "Name", None);
        return vec![("Enter", "save"), ("Esc", "cancel"), ("Ctrl+U", "clear")];
    }
    let mut keys = vec![("Enter", "import"), ("F1", "keys")];
    let message = match review.source {
        Source::Example(_) => {
            keys.extend([
                ("Tab", "table"),
                ("j/k", "column"),
                ("h/l", "sample"),
                ("r", "rename"),
            ]);
            let count = review.plan.tables.len();
            format!("Create all {count} tables · Tab to review each")
        }
        Source::File(_) => {
            keys.extend([("r", "table"), ("c", "column")]);
            if review.plan.mode == Mode::Create {
                keys.extend([("a", "append"), ("t", "type"), ("p", "key"), ("n", "null")]);
                "Empty fields become NULL · ? allows NULL".into()
            } else {
                keys.push(("a", "create"));
                "Append by column name · Use existing types".into()
            }
        }
    };
    keys.extend([("Esc", "back"), ("q", "close")]);
    hint(frame, area, &message);
    keys
}

fn schema(frame: &mut Frame, area: Rect, review: &Review) {
    let tables = &review.plan.tables;
    let table = &tables[review.table];
    let [title, grid] = Layout::vertical([Length(1), Min(1)]).areas(area);
    let mode = match review.plan.mode {
        Mode::Create => "Create ",
        Mode::Append => "Append ",
    };
    let mut line = Line::from(vec![
        mode.fg(ACCENT),
        table.name.as_str().bold(),
        format!("  ·  {} rows", table.count).into(),
    ]);
    if tables.len() > 1 {
        line.push_span(format!("  ·  {}/{} tables", review.table + 1, tables.len()).dim());
    }
    frame.render_widget(line, title);
    let width = usize::from(grid.width);
    let name_width = (width / 3).min(32);
    let sample = &table.sample[review.sample];
    let col = review.column.index;
    let top = (col + 1).saturating_sub(grid.height.saturating_sub(1) as usize);
    let rows = table.columns.iter().enumerate().skip(top).map(|(i, c)| {
        let kind = match c.kind {
            Kind::Text => "Text",
            Kind::Real => "Real",
            Kind::Integer => "Int",
        };
        let ty = if table.primary_key == Some(i) && review.plan.mode == Mode::Create {
            "Int PK".to_owned()
        } else if c.nullable {
            format!("{kind}?")
        } else {
            kind.to_owned()
        };
        let mut detail = match sample[i].as_str() {
            "" => "NULL".to_owned(),
            s => s.replace(['\r', '\n'], "↵").replace(char::is_control, " "),
        };
        if let Some(parent) = c.parent {
            let target = &tables[parent];
            write!(detail, "  → {}.{}", target.name, target.columns[0].name).unwrap();
        }
        let row = Row::new([
            cell(&c.name, name_width),
            ty,
            cell(&detail, width.saturating_sub(name_width + 8)),
        ]);
        if i == col { row.black().on_cyan() } else { row }
    });
    let label = if width < 36 { "Row" } else { "Sample" };
    let heading = format!("{label} {}/{}", review.sample + 1, table.sample.len());
    let header = Row::new(["Column", "Type", &heading]).fg(ACCENT);
    let widths = [Length(super::saturating_u16(name_width)), Length(6), Min(1)];
    let table = Table::new(rows, widths).header(header);
    frame.render_widget(table, grid);
}
