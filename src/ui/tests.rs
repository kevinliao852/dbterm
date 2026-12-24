use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Terminal,
    backend::TestBackend,
    layout::Size,
    style::{Color, Modifier},
};

use super::{draw, saturating_u16};
use crate::{
    app::{App, Screen, Tab, Workspace},
    editor::Editor,
    model::{Engine, Output, Suggestion},
    worker::Request,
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

fn press(app: &mut App, code: KeyCode) -> Option<Request> {
    app.key(code.into(), Size::new(28, 11), Path::new(""))
}

fn submit_sql(app: &mut App) -> String {
    let Some(Request::Sql(sql)) = press(app, KeyCode::Enter) else {
        panic!("Enter should submit SQL");
    };
    sql
}

#[test]
fn shortcut_help_preserves_the_query_and_cursor() {
    let mut app = workspace(Workspace::default());
    app.paste("SELECT ?");
    press(&mut app, KeyCode::Left);
    let (before, cursor) = render(&app, 28, 11);
    assert!(before.contains("F1 help"), "{before}");

    press(&mut app, KeyCode::F(1));
    let (wide, _) = render(&app, 80, 24);
    assert!(wide.contains("Ctrl+W") && wide.contains("Ctrl+C"), "{wide}");
    let (help, _) = render(&app, 28, 11);
    assert!(help.contains("Ctrl+W") && help.contains("Esc"), "{help}");
    assert!(press(&mut app, KeyCode::Enter).is_none());
    press(&mut app, KeyCode::Backspace);
    app.paste("ignored");
    press(&mut app, KeyCode::End);
    let (last, _) = render(&app, 28, 11);
    assert!(
        last.contains("Ctrl+C") && !last.contains("Ctrl+W"),
        "{last}"
    );
    press(&mut app, KeyCode::Esc);

    let (after, screen) = render(&app, 28, 11);
    assert_eq!(before, after);
    assert_eq!(cursor.cursor_position(), screen.cursor_position());
    assert_eq!(submit_sql(&mut app), "SELECT ?");
}

#[test]
fn only_text_changes_invalidate_reviewed_sql() {
    let mut app = workspace(Workspace {
        tab: Tab::Ai,
        question: Editor::new("First name?"),
        suggestion: Some(Suggestion {
            sql: "SELECT name FROM users".into(),
            explanation: "User names".into(),
        }),
        ..Workspace::default()
    });
    let ctrl = |app: &mut App, c| {
        app.key(
            KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL),
            Size::new(80, 24),
            Path::new(""),
        )
    };
    for key in ['d', 'b', 'f', 'y'] {
        assert!(ctrl(&mut app, key).is_none());
    }
    assert!(render(&app, 80, 24).0.contains("SELECT name FROM users"));
    ctrl(&mut app, 'w');
    assert!(!render(&app, 80, 24).0.contains("SELECT name FROM users"));
    assert!(ctrl(&mut app, 'e').is_none());
    assert!(app.error.unwrap().contains("Generate SQL before executing"));
}

#[test]
fn complete_a_keyword_after_visiting_ask_ai() {
    let mut app = workspace(Workspace::default());
    let (empty, _) = render(&app, 28, 11);
    assert!(empty.contains("SELECT 1") && empty.contains("SEL + Tab"));
    for c in "sEl".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    let (hint, screen) = render(&app, 28, 11);
    assert!(hint.contains("sElECT"), "{hint}");
    assert!(
        hint.contains("Tab completes SELECT") && hint.contains("Shift+Tab"),
        "{hint}"
    );
    let cell = &screen.buffer()[screen.cursor_position()];
    assert_eq!(cell.symbol(), "E");
    if crossterm::style::Colored::ansi_color_disabled() {
        assert_eq!(cell.fg, Color::Reset);
    } else {
        assert_eq!(cell.fg, Color::LightCyan);
    }
    assert!(cell.modifier.contains(Modifier::ITALIC));
    assert!(!cell.modifier.contains(Modifier::DIM));
    press(&mut app, KeyCode::BackTab);
    app.paste("FR");
    let (ai, _) = render(&app, 28, 11);
    assert!(ai.contains("Question") && !ai.contains("FROM"));
    press(&mut app, KeyCode::Tab);
    assert!(press(&mut app, KeyCode::Tab).is_none());
    app.paste(" 6 * 7 AS answer");
    assert_eq!(submit_sql(&mut app), "SELECT 6 * 7 AS answer");
}

#[test]
fn enter_ignores_a_suggestion_that_only_fits_on_the_border() {
    let mut app = workspace(Workspace::default());
    let sql = "SELECT 12345678901 fr";
    app.paste(sql);
    for height in [11, 24] {
        let (view, _) = render(&app, 28, height);
        assert!(
            view.contains(sql) && view.contains("Tab completes FROM"),
            "{view}"
        );
    }
    assert_eq!(submit_sql(&mut app), sql);
}

#[test]
fn tab_uppercases_only_the_completed_keyword() {
    for (input, expected) in [
        ("-- note\nsel", "-- note\nSELECT"),
        ("select '台北'\tFr", "select '台北'\tFROM"),
        ("/* note */ wh", "/* note */ WHERE"),
        ("JO", "JOIN"),
        ("ORD", "ORDER"),
        ("GRO", "GROUP"),
        ("INS", "INSERT"),
    ] {
        let mut app = workspace(Workspace::default());
        app.paste(&format!("{input} 名"));
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Tab);
        app.paste(" t AS");
        assert_eq!(submit_sql(&mut app), format!("{expected} t AS 名"));
    }
}

#[test]
fn tab_switches_when_the_cursor_is_outside_a_keyword_prefix() {
    for (engine, input) in [
        (Engine::Sqlite, "s"),
        (Engine::Sqlite, "SELECT"),
        (Engine::Sqlite, "OR"),
        (Engine::Sqlite, "name_sel"),
        (Engine::Sqlite, "台sel"),
        (Engine::Sqlite, "t.sel"),
        (Engine::Sqlite, "t. /* note */ sel"),
        (Engine::Sqlite, "[my sel"),
        (Engine::Sqlite, "SELECT 'it''s sel"),
        (Engine::Postgres, "\"my sel"),
        (Engine::Postgres, "$tag$my sel"),
        (Engine::Postgres, "/* first\nsel"),
        (Engine::MySql, "`my sel"),
        (Engine::MySql, "# sel"),
        (Engine::MySql, "-- sel"),
    ] {
        let mut app = workspace(Workspace::default());
        app.engine = engine;
        app.paste(input);
        press(&mut app, KeyCode::Tab);
        assert!(render(&app, 28, 11).0.contains("Question"), "{input}");
    }

    let mut app = workspace(Workspace::default());
    app.paste("SELECT");
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Tab);
    assert!(render(&app, 28, 11).0.contains("Question"));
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
