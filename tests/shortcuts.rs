use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use tempfile::TempDir;

struct Terminal(TempDir);

impl Terminal {
    fn command(&self) -> Command {
        let mut command = Command::new("tmux");
        command
            .env_remove("TMUX")
            .env("HOME", self.0.path())
            .current_dir(self.0.path())
            .args(["-u", "-f", "/dev/null", "-S"])
            .arg(self.0.path().join("tmux.sock"));
        command
    }

    fn tmux(&self, args: &[&str]) -> String {
        let output = self
            .command()
            .args(args)
            .output()
            .expect("tmux is required");
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn wait_for(&self, expected: &[&str]) -> String {
        self.wait_for_output(&["capture-pane", "-p"], expected)
    }

    fn wait_for_output(&self, args: &[&str], expected: &[&str]) -> String {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let output = self.tmux(args);
            if expected.iter().all(|s| output.contains(s)) {
                return output;
            }
            assert!(
                Instant::now() < deadline,
                "Missing {expected:?} in:\n{output}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.command().arg("kill-server").output();
    }
}

#[test]
#[ignore = "requires tmux"]
fn terminal_shortcuts() {
    let term = Terminal(tempfile::tempdir().unwrap());
    let binary = env!("CARGO_BIN_EXE_dbterm");
    term.tmux(&[
        "new-session",
        "-d",
        "-x",
        "100",
        "-y",
        "30",
        binary,
        "--config",
        "test.yaml",
    ]);
    term.wait_for(&["Choose a database"]);
    term.tmux(&["send-keys", "3", "C-u", ":memory:", "Enter"]);
    term.wait_for(&["Save this connection?"]);
    term.tmux(&["send-keys", "n"]);
    term.wait_for(&["SQL composer"]);
    check_bindings(&term);

    term.tmux(&["send-keys", "C-u", "SELECT wrong_word"]);
    term.wait_for(&["SELECT wrong_word"]);
    term.tmux(&["send-keys", "C-w", "42", "Enter"]);
    let result = term.wait_for(&["SELECT 42", "1 row", "│ 42 "]);
    println!("Ctrl+W: SELECT wrong_word → SELECT 42 → 1 row");

    let tty = term.tmux(&["display-message", "-p", "#{pane_tty}"]);
    fs::write(tty.trim(), b"\x1b[2J\x1b[Hscreen cleared").unwrap();
    term.wait_for(&["screen cleared"]);
    term.tmux(&["send-keys", "C-l"]);
    assert_eq!(term.wait_for(&["1 row", "SELECT 42"]), result);

    term.tmux(&["send-keys", "F1"]);
    term.wait_for(&["Keyboard shortcuts", "Ctrl+W", "Ctrl+C"]);
    term.tmux(&["send-keys", "Enter", "x", "Escape"]);
    assert_eq!(term.wait_for(&["1 row", "SELECT 42"]), result);

    term.tmux(&["resize-window", "-x", "56", "-y", "12"]);
    term.tmux(&["send-keys", "F1"]);
    let first = term.wait_for(&["Keyboard shortcuts", "Edit text", "Ctrl+W"]);
    let cursor = [
        "display-message",
        "-p",
        "cursor=(#{cursor_x},#{cursor_y}), visible=#{cursor_flag}",
    ];
    for (key, position) in [("l", "3,1"), ("j", "3,2"), ("h", "2,2"), ("k", "2,1")] {
        term.tmux(&["send-keys", key]);
        term.wait_for_output(&cursor, &[&format!("cursor=({position}), visible=1")]);
    }
    term.tmux(&["send-keys", "G"]);
    term.wait_for(&["Quit from any screen"]);
    term.tmux(&["send-keys", "g", "g"]);
    assert_eq!(term.wait_for(&["Edit text"]), first);
    term.tmux(&["send-keys", "q"]);
    term.wait_for(&["SQL composer", "SELECT 42"]);
    println!("F1: l j h k moved the cursor, G and gg jumped, q restored SELECT 42");
}

fn check_bindings(term: &Terminal) {
    let cases: &[(&str, &[&str], &str)] = &[
        ("C-w", &["ab cd_ef.  "], "ab |"),
        ("C-b", &["ab cd"], "ab c|d"),
        ("C-f", &["ab cd", "Home"], "a|b cd"),
        ("C-h", &["ab cd"], "ab c|"),
        ("C-d", &["ab cd", "Home"], "|b cd"),
        ("C-k", &["ab cd", "Left"], "ab c|"),
        ("C-y", &["ab cd", "C-u"], "ab cd|"),
        ("C-t", &["ab cd"], "ab dc|"),
        ("C-p", &["abc", "C-j", "de"], "ab|c\nde"),
        ("C-n", &["ab", "C-j", "cde", "Up"], "ab\ncd|e"),
        ("M-b", &["ab cd_ef.  "], "ab cd_|ef."),
        ("C-Left", &["ab cd_ef.  "], "ab cd_|ef."),
        ("M-f", &["ab cd", "Home"], "ab| cd"),
        ("C-Right", &["ab cd", "Home"], "ab| cd"),
        ("M-BSpace", &["ab cd_ef.  "], "ab cd_|"),
        ("M-d", &["ab cd", "Home"], "| cd"),
        ("C-Delete", &["ab cd", "Home"], "| cd"),
        ("M-Delete", &["ab cd", "Home"], "| cd"),
        ("C-Home", &["ab", "C-j", "cd"], "|ab\ncd"),
        ("C-End", &["ab", "C-j", "cd", "Up"], "ab\ncd|"),
        ("M-<", &["ab", "C-j", "cd"], "|ab\ncd"),
        ("M->", &["ab", "C-j", "cd", "Up"], "ab\ncd|"),
        ("M-u", &["ab cd", "Home"], "AB| cd"),
        ("M-c", &["ab cd", "Home"], "Ab| cd"),
        ("C-a", &["ab cd"], "|ab cd"),
        ("C-e", &["ab cd", "Home"], "ab cd|"),
        ("C-u", &["ab", "C-j", "cd"], "|"),
        ("C-j", &["ab"], "ab\n|"),
        ("BSpace", &["ab"], "a|"),
        ("Delete", &["ab", "Home"], "|b"),
    ];
    let mut failures = Vec::new();
    for (index, &(key, setup, expected)) in cases.iter().enumerate() {
        let marker = format!("@{index}@");
        let mut keys = vec!["send-keys", "C-u"];
        keys.extend_from_slice(setup);
        keys.extend([key, &marker]);
        term.tmux(&keys);
        let pane = term.wait_for(&[&marker]);
        let (_, composer) = pane.split_once("SQL composer").unwrap();
        let text = composer
            .lines()
            .skip(1)
            .map_while(|line| line.trim().strip_prefix("│ ")?.strip_suffix('│'))
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        let actual = text.trim_end().replace(&marker, "|");
        if actual != expected {
            failures.push(format!(
                "{key} after {setup:?}: got {actual:?}, expected {expected:?}"
            ));
        }
    }
    println!(
        "{} of {} editing shortcuts passed",
        cases.len() - failures.len(),
        cases.len()
    );
    assert!(
        failures.is_empty(),
        "Cursor marked by |\n{}",
        failures.join("\n")
    );
}
