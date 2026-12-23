use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend, layout::Size};

use super::{draw, saturating_u16};
use crate::{
    app::{App, Screen, Tab, Workspace},
    editor::Editor,
    model::{Engine, Output, Suggestion},
};

fn render(app: &App, width: u16, height: u16) -> (String, TestBackend) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| draw(f, app)).unwrap();
    let backend = terminal.backend();
    let mut text = String::new();
    for row in backend.buffer().content.chunks(usize::from(width)) {
        for cell in row {
            text.push_str(cell.symbol());
        }
        text.push('\n');
    }
    (text, backend.clone())
}

fn workspace(w: Workspace) -> App {
    App {
        screen: Screen::Workspace(Box::new(w)),
        ..App::default()
    }
}

#[test]
fn terminal_dimensions_saturate_at_u16_max() {
    let limit = usize::from(u16::MAX);
    assert_eq!(saturating_u16(limit - 1), u16::MAX - 1);
    assert_eq!(saturating_u16(limit), u16::MAX);
    assert_eq!(saturating_u16(limit + 1), u16::MAX);
}

#[test]
fn connection_shows_the_address_without_the_password() {
    let mut app = App::default();
    let (menu, _) = render(&app, 40, 12);
    for label in ["MySQL", "PostgreSQL", "SQLite"] {
        assert!(menu.contains(label));
    }

    app.engine = Engine::Postgres;
    app.screen = Screen::Connect(Editor::new(
        "postgres://user:secret@example.com:5432/demo?sslmode=require",
    ));
    for width in [40, 110] {
        let (view, _) = render(&app, width, 12);
        assert!(!view.contains("secret"));
        assert!(view.contains(":5432/demo"));
    }
}

#[test]
fn editor_keeps_the_cursor_after_the_last_wide_grapheme() {
    let app = workspace(Workspace {
        sql: Editor::new(&format!("{}SELECT 台北", "first line\n".repeat(15))),
        ..Workspace::default()
    });
    for (width, height) in [(40, 12), (80, 24), (160, 50)] {
        let (view, screen) = render(&app, width, height);
        assert!(view.contains("SELECT"));
        let pos = screen.cursor_position();
        assert_eq!(screen.buffer()[(pos.x - 2, pos.y)].symbol(), "北");
        assert!(view.lines().last().unwrap().contains("Enter run"));
    }
}

#[test]
fn errors_replace_the_table_once_and_leave_the_editor_in_place() {
    let mut app = workspace(Workspace {
        sql_output: Some(Output::Affected(1)),
        ..Workspace::default()
    });
    let (before, _) = render(&app, 80, 24);
    assert!(before.contains("1 row affected"));
    app.error = Some("no such table: users".into());
    let (after, _) = render(&app, 80, 24);
    assert!(!after.contains("1 row affected"));
    assert_eq!(after.matches("no such table: users").count(), 1);
    assert!(after.find("no such table").unwrap() < after.find("SQL composer").unwrap());
    let editor_row = |view: &str| view.lines().position(|line| line.contains("SQL composer"));
    assert_eq!(editor_row(&before), editor_row(&after));
}

#[test]
fn last_column_and_schema_disclosure_stay_visible_in_a_narrow_pane() {
    let mut app = workspace(Workspace {
        tab: Tab::Ai,
        ai_output: Some(Output::Rows {
            columns: vec!["one".into(), "two".into(), "three".into(), "four".into()],
            rows: vec![vec!["A".into(), "B".into(), "C".into(), "D".into()]],
            truncated: true,
        }),
        ..Workspace::default()
    });
    let (first, _) = render(&app, 40, 12);
    assert!(first.contains("Sends schema and question"));
    assert!(first.contains("Truncated"));
    assert!(!first.contains("four"));
    app.key(
        KeyEvent::new(KeyCode::Char('l'), KeyModifiers::ALT),
        Size::new(40, 12),
        Path::new(""),
    );
    let (shifted, _) = render(&app, 40, 12);
    assert!(shifted.contains("four"));
}

#[test]
fn page_down_does_not_skip_rows_under_the_preview() {
    let mut app = workspace(Workspace {
        tab: Tab::Ai,
        suggestion: Some(Suggestion {
            sql: "SELECT id FROM users ORDER BY id".into(),
            explanation: "One row per user.".into(),
        }),
        ai_output: Some(Output::Rows {
            columns: vec!["id".into()],
            rows: (1..=8).map(|i| vec![format!("user-{i}")]).collect(),
            truncated: false,
        }),
        ..Workspace::default()
    });
    for i in 1..=8 {
        let (view, _) = render(&app, 40, 12);
        assert!(view.contains(&format!("user-{i}")), "{view}");
        app.key(KeyCode::PageDown.into(), Size::new(40, 12), Path::new(""));
    }
}

#[test]
fn long_generated_sql_can_be_reviewed_to_the_end_and_resized() {
    let mut app = workspace(Workspace {
        tab: Tab::Ai,
        suggestion: Some(Suggestion {
            sql: format!("SELECT id\n{}FROM users", "  , display_name\n".repeat(8)),
            explanation: "Lists all users.".into(),
        }),
        ..Workspace::default()
    });
    let (first, _) = render(&app, 40, 12);
    assert!(first.contains("SELECT id"));
    assert!(first.contains("Ctrl+E"));
    assert!(!first.contains("FROM users"));
    for _ in 0..15 {
        app.key(
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT),
            Size::new(40, 12),
            Path::new(""),
        );
    }
    let (last, _) = render(&app, 40, 12);
    assert!(last.contains("FROM users"));
    assert!(last.contains("Lists all users."));
    let (full, _) = render(&app, 120, 50);
    assert!(full.contains("SELECT id") && full.contains("FROM users"));
}
