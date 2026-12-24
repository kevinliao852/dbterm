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
    assert!(
        help.contains("Ctrl+W") && help.contains("Esc/q close") && help.contains("hjkl move"),
        "{help}"
    );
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
fn vim_motions_move_the_help_cursor_even_when_the_whole_page_fits() {
    use KeyCode::Char;
    let mut app = App::default();
    let size = Size::new(80, 24);
    app.key(KeyCode::F(1).into(), size, Path::new(""));
    let (page, screen) = render(&app, size.width, size.height);
    assert!(page.contains("Ctrl+W") && page.contains("Ctrl+C"), "{page}");
    assert!(screen.cursor_visible(), "Help needs a reading cursor");
    for (key, expected) in [
        ('l', "dit text"),
        ('j', "trl+W"),
        ('h', "Ctrl+W"),
        ('k', "Edit text"),
        ('w', "text"),
        ('e', "t "),
        ('b', "text"),
        ('0', "Edit text"),
        ('j', "Ctrl+W"),
        ('w', "+W"),
        ('w', "W "),
        ('$', "I "),
        ('w', "Alt+Backspace"),
        ('b', "AI "),
        ('^', "Ctrl+W"),
    ] {
        app.key(Char(key).into(), size, Path::new(""));
        let (page, screen) = render(&app, size.width, size.height);
        let cursor = screen.cursor_position();
        let line = page.lines().nth(usize::from(cursor.y)).unwrap();
        let text: String = line.chars().skip(usize::from(cursor.x)).collect();
        assert!(text.starts_with(expected), "{key} at {cursor:?}: {line}");
    }
}

#[test]
fn help_scrolls_by_line_half_page_and_page_without_editing_sql() {
    let mut app = workspace(Workspace::default());
    app.paste("SELECT ?");
    press(&mut app, KeyCode::Left);
    let size = Size::new(56, 12);
    let key = |app: &mut App, event| {
        assert!(app.key(event, size, Path::new("")).is_none());
        render(app, size.width, size.height).0
    };
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    let top = key(&mut app, KeyCode::F(1).into());
    for (down, up, rows) in [('e', 'y', 1), ('d', 'u', 5), ('f', 'b', 9)] {
        let page = key(&mut app, ctrl(down));
        assert_eq!(page.lines().nth(1), top.lines().nth(1 + rows), "{page}");
        assert_eq!(key(&mut app, ctrl(up)), top);
    }
    let end = key(&mut app, KeyCode::Char('G').into());
    assert!(end.contains("Quit from any screen"), "{end}");
    assert_eq!(key(&mut app, KeyCode::Char('g').into()), end);
    assert_eq!(key(&mut app, KeyCode::Char('g').into()), top);
    key(&mut app, KeyCode::Char('q').into());
    app.paste("1");
    assert_eq!(submit_sql(&mut app), "SELECT 1?");
}

#[test]
fn help_cursor_tracks_the_visible_lines_on_a_small_screen() {
    let mut app = App::default();
    press(&mut app, KeyCode::F(1));
    for (key, y) in [('M', 5), ('H', 1), ('L', 9), ('j', 9)] {
        press(&mut app, KeyCode::Char(key));
        let (page, screen) = render(&app, 28, 11);
        assert_eq!(screen.cursor_position().y, y, "{key}\n{page}");
        assert_eq!(page.contains("Edit text"), key != 'j', "{key}\n{page}");
    }
    press(&mut app, KeyCode::Char('G'));
    let (page, wide) = render(&app, 80, 24);
    assert!(wide.cursor_visible());
    let row = usize::from(wide.cursor_position().y);
    assert!(page.lines().nth(row).unwrap().contains("Ctrl+C"), "{page}");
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

#[test]
fn csv_review_moves_without_typing_and_esc_restores_the_workspace() -> anyhow::Result<()> {
    use crate::{import::Source, worker::Reply};
    use KeyCode::{Char, Enter, Esc, F};
    let mut app = workspace(Workspace::default());
    app.paste("SELECT 3");
    press(&mut app, F(2));
    assert!(!app.esc_quits());
    press(&mut app, Char('i'));
    for c in "hjklq.csv".chars() {
        press(&mut app, Char(c));
    }
    let Some(Request::Preview(Source::File(path))) = press(&mut app, Enter) else {
        panic!("Expected a preview before writing");
    };
    assert_eq!(path, "hjklq.csv");
    let plan = crate::import::Plan::from_csv(
        "hjklq",
        "id,code,qty,memo,total\n1,007,4,,3.5\n2,008,9,hi,7.2",
    )?;
    app.receive(Ok(Reply::Preview(Source::File(path), plan)));
    let first = render(&app, 28, 11).0;
    assert!(
        first.contains("007") && first.contains("Enter import"),
        "{first}"
    );
    press(&mut app, Char('G'));
    press(&mut app, Char('l'));
    let last = render(&app, 28, 11).0;
    assert!(last.contains("7.2") && !last.contains("id "), "{last}");
    for c in "ggh".chars() {
        press(&mut app, Char(c));
    }
    assert_eq!(render(&app, 28, 11).0, first);
    for key in "jtcq".chars() {
        press(&mut app, Char(key));
    }
    press(&mut app, Enter);
    let review = render(&app, 80, 24).0;
    let edited = review.lines().find(|row| row.contains("codeq")).unwrap();
    assert!(edited.contains("Int"), "{review}");
    press(&mut app, Esc);
    assert!(render(&app, 80, 24).0.contains("hjklq.csv"));
    press(&mut app, Esc);
    press(&mut app, Char('q'));
    assert!(app.esc_quits());
    assert_eq!(submit_sql(&mut app), "SELECT 3");
    Ok(())
}
