pub mod help;
mod import;
mod results;
#[cfg(test)]
mod tests;
mod text;

use ratatui::{
    Frame,
    layout::{
        Constraint::{Length, Min},
        Layout, Margin, Rect, Size,
    },
    style::{Color, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Padding, Paragraph, Wrap},
};

use crate::{
    app::{App, Completion, Screen, Tab, Workspace},
    model::Engine,
};

const ACCENT: Color = Color::Cyan;
const BORDER: Color = Color::DarkGray;
const MIN_SIZE: Size = Size::new(28, 11);

fn completion_color() -> Color {
    if crossterm::style::Colored::ansi_color_disabled_memoized() {
        Color::Reset
    } else {
        Color::LightCyan
    }
}

fn saturating_u16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

pub fn too_small(size: Size) -> bool {
    size.width < MIN_SIZE.width || size.height < MIN_SIZE.height
}

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if too_small(area.as_size()) {
        let message = format!("Resize to {} × {}", MIN_SIZE.width, MIN_SIZE.height);
        frame.render_widget(Paragraph::new(message).centered(), area);
        return;
    }
    if let Some(help) = app.help {
        return help::draw(frame, help);
    }
    match &app.screen {
        Screen::Workspace(workspace) => workspace_page(frame, app, workspace),
        _ => connection_page(frame, app),
    }
}

fn panel(title: Line<'_>, color: Color) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(color)
        .title_style(Color::Reset)
        .padding(Padding::horizontal(1))
        .title(title)
}

fn choice<'a>(label: impl Into<Span<'a>>, selected: bool) -> Span<'a> {
    if selected {
        label.into().black().on_cyan().bold()
    } else {
        label.into()
    }
}

fn hints(width: u16, actions: &[(&'static str, &'static str)]) -> Line<'static> {
    let mut line = Line::default();
    for &(key, action) in actions {
        let gap = if line.spans.is_empty() { "" } else { "  " };
        let hint = Line::from(vec![
            gap.into(),
            key.fg(ACCENT).bold(),
            " ".into(),
            action.into(),
        ]);
        if line.width() + hint.width() <= width as usize {
            line.spans.extend(hint.spans);
        }
    }
    line
}

fn connection_page(frame: &mut Frame, app: &App) {
    let width = if matches!(app.screen, Screen::Connect(_)) {
        74
    } else {
        56
    };
    let card = frame.area().centered(Length(width), Length(12));
    let block = panel(" DBTerm ".fg(ACCENT).bold().into(), BORDER)
        .title(Line::from(vec![" F1 ".fg(ACCENT).bold(), "help ".into()]).right_aligned());
    let inner = block.inner(card);
    frame.render_widget(block, card);

    let [body, status, help] = Layout::vertical([Min(5), Length(2), Length(1)]).areas(inner);
    let body = body.centered_vertically(Length(6));
    let [title, subtitle, _, fields] =
        Layout::vertical([Length(1), Length(1), Min(0), Length(3)]).areas(body);

    let actions: &[(&str, &str)] = match &app.screen {
        Screen::Choose => {
            frame.render_widget("Choose a database".bold(), title);
            frame.render_widget("Select an engine.".dim(), subtitle);
            engine_choices(frame, fields, app);
            &[
                ("↑↓", "move"),
                ("Enter", "select"),
                ("1-3", "quick select"),
                ("Esc", "quit"),
            ]
        }
        Screen::Connect(editor) => {
            frame.render_widget(format!("Connect to {}", app.engine.label()).bold(), title);
            let hint = if app.engine == Engine::Sqlite {
                "Enter a path or :memory:"
            } else {
                "Edit the connection URI."
            };
            frame.render_widget(hint.dim(), subtitle);
            let block = panel(" Connection URI ".bold().into(), ACCENT);
            let input = block.inner(fields);
            frame.render_widget(block, fields);
            text::editor(
                frame,
                input,
                &editor.masked(app.engine),
                "Enter a URI…",
                None,
            );
            &[("Enter", "connect"), ("Ctrl+U", "clear"), ("Esc", "back")]
        }
        Screen::Confirm { save, template } => {
            frame.render_widget("Save this connection?".bold(), title);
            let hint = match template {
                Some(_) => "Passwords are not saved.".dim(),
                None if subtitle.width < 47 => "Cannot save URI options.".yellow(),
                None => "This URI contains options that cannot be saved.".yellow(),
            };
            frame.render_widget(hint, subtitle);
            for ((label, value), row) in [(" Yes ", true), (" No  ", false)]
                .into_iter()
                .zip(fields.rows())
            {
                let active = *save == value;
                frame.render_widget(
                    Line::from(vec![
                        if active {
                            "› ".fg(ACCENT)
                        } else {
                            "  ".into()
                        },
                        choice(label, active),
                    ]),
                    row,
                );
            }
            &[("↑↓", "move"), ("Enter", "confirm"), ("Y/N", "choose")]
        }
        Screen::Workspace(_) => unreachable!(),
    };
    draw_status(frame, status, app, Wrap { trim: true });
    frame.render_widget(hints(help.width, actions), help);
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App, wrap: Wrap) {
    let message = if let Some(error) = &app.error {
        Paragraph::new(error.as_str()).red().wrap(wrap)
    } else if let Some(message) = app.busy {
        Paragraph::new(message).fg(ACCENT)
    } else {
        return;
    };
    frame.render_widget(ratatui::widgets::Clear, area);
    frame.render_widget(message, area);
}

fn menu_line(key: impl std::fmt::Display, label: Span<'_>, active: bool) -> Line<'_> {
    let shortcut = choice(format!(" {key} "), active);
    let marker = if active {
        "  › ".fg(ACCENT)
    } else {
        "    ".into()
    };
    Line::from(vec![shortcut, marker, label.bold()])
}

fn engine_choices(frame: &mut Frame, fields: Rect, app: &App) {
    for ((i, engine), area) in Engine::ALL.into_iter().enumerate().zip(fields.rows()) {
        let label = format!("{:<12}", engine.label());
        let mut line = menu_line(i + 1, label.into(), engine == app.engine);
        if app.saved.contains_key(&engine) {
            line.push_span("saved".green());
        } else if area.width >= 40 {
            let kind = if engine == Engine::Sqlite {
                "File or memory"
            } else {
                "Network"
            };
            line.push_span(kind.dim());
        }
        frame.render_widget(line, area);
    }
}

fn layout(area: Rect, workspace: &Workspace) -> ([Rect; 5], Vec<Line<'_>>) {
    let area = area.inner(Margin::new(1, 0));
    let mut lines = Vec::new();
    if let (Tab::Ai, Some(suggestion)) = (workspace.tab, &workspace.suggestion) {
        let width = area.width.saturating_sub(4).max(1);
        for (_, sql) in text::wrap(&suggestion.sql, width) {
            lines.push(Line::from(sql.replace(char::is_control, " ")));
        }
        if !suggestion.explanation.is_empty() {
            for (_, explanation) in text::wrap(&suggestion.explanation, width) {
                lines.push(Line::from(explanation.dim()));
            }
        }
    }
    let review_height = if lines.is_empty() {
        0
    } else {
        saturating_u16(lines.len() + 2).min(area.height / 3)
    };
    let panels = Layout::vertical([
        Length(1),
        Length(review_height),
        Min(3),
        Length((area.height / 4).clamp(3, 10)),
        Length(1),
    ])
    .areas(area);
    (panels, lines)
}

pub fn page_rows(size: Size, workspace: &Workspace) -> usize {
    let ([_, _, table, _, _], _) = layout(size.into(), workspace);
    table.height.saturating_sub(3).max(1).into()
}

pub fn preview_limit(size: Size, workspace: &Workspace) -> u16 {
    let ([_, review, _, _, _], lines) = layout(size.into(), workspace);
    let visible = usize::from(review.height.saturating_sub(2));
    saturating_u16(lines.len().saturating_sub(visible))
}

fn workspace_page(frame: &mut Frame, app: &App, workspace: &Workspace) {
    if let Some(overlay) = &workspace.overlay {
        return import::draw(frame, app, overlay);
    }
    let ([tabs, review, table, input, help], lines) = layout(frame.area(), workspace);
    let ai = workspace.tab == Tab::Ai;
    let completion = workspace.completion(app.engine);

    let mut title = Line::default();
    if tabs.width >= 54 {
        title.push_span("DBTerm   ".fg(ACCENT).bold());
    }
    title.push_span(choice(" SQL ", !ai));
    title.push_span(" ");
    title.push_span(choice(" Ask AI ", ai));
    let switch = match &completion {
        None => "  Tab switch",
        Some(_) if tabs.width < 32 => " Shift+Tab ↔",
        Some(_) => "  Shift+Tab switch",
    };
    title.push_span(switch.dim());
    if tabs.width as usize >= title.width() + app.engine.label().len() + 4 {
        frame.render_widget(
            Line::from(vec!["● ".green(), app.engine.label().into()]).right_aligned(),
            tabs,
        );
    }
    frame.render_widget(title, tabs);
    if !review.is_empty() {
        let block = panel(" Generated SQL ".bold().into(), Color::Yellow);
        let inner = block.inner(review);
        let limit = lines.len().saturating_sub(inner.height as usize);
        let offset = (workspace.preview_scroll as usize).min(limit);
        let block = if limit > 0 {
            block.title_bottom(
                Line::from(format!(" Alt+↑↓  {}/{} ", offset + 1, limit + 1)).right_aligned(),
            )
        } else {
            block
        };
        frame.render_widget(block, review);
        for (line, rect) in lines.into_iter().skip(offset).zip(inner.rows()) {
            frame.render_widget(line, rect);
        }
    }
    results::draw(frame, table, app, workspace);

    let (label, editor, placeholder) = if ai {
        (
            " Question ",
            &workspace.question,
            "Ask a question about your data…",
        )
    } else {
        (" SQL composer ", &workspace.sql, "Try SELECT 1")
    };
    let mut block = panel(label.bold().into(), ACCENT);
    if ai {
        let disclosure = if input.width >= 32 {
            " Sends schema and question "
        } else {
            " Sends schema + question "
        };
        block = block.title_bottom(Line::from(disclosure).right_aligned().dim());
    } else if let Some(completion) = &completion {
        let hint = Line::from(vec![
            " Tab ".fg(completion_color()).bold(),
            format!("completes {} ", completion.keyword).into(),
        ]);
        block = block.title_bottom(hint.right_aligned());
    } else if editor.text().is_empty() {
        block = block.title_bottom(
            Line::from(" SEL + Tab → SELECT ")
                .right_aligned()
                .fg(completion_color()),
        );
    }
    let field = block.inner(input);
    frame.render_widget(block, input);
    let suffix = completion.as_ref().map(Completion::suffix);
    text::editor(frame, field, editor, placeholder, suffix);

    let mut keys = vec![("Enter", if ai { "generate" } else { "run" })];
    if !review.is_empty() {
        keys.insert(0, ("Ctrl+E", "execute"));
    }
    let import = if help.width >= 34 {
        "import CSV"
    } else {
        "CSV"
    };
    keys.extend([
        ("F1", "help"),
        ("F2", import),
        ("Ctrl+J", "newline"),
        ("Ctrl+U", "clear"),
        ("Ctrl+W", "cut word"),
        ("Esc", "quit"),
    ]);
    frame.render_widget(hints(help.width, &keys), help);
}
