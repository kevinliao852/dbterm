"""Drive the built DBTerm binary through a private tmux server."""

import json
import os
import shlex
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


class Responses(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        prompt = body["input"][1]["content"]
        if self.path != "/v1/responses" or "CREATE TABLE sample" not in prompt or "private-row" in prompt:
            self.send_error(400, "Expected schema without table rows")
            return
        if "First name?" in prompt:
            sql = "SELECT name FROM sample LIMIT 1"
        else:
            sql = "DROP TABLE sample"
        text = json.dumps({"sql": sql, "explanation": "Local test response."})
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"output": [{"content": [
            {"type": "output_text", "text": text}
        ]}]}).encode())


def smoke(binary, home, port):
    env = dict(os.environ, HOME=str(home), DEBUG="1", OPENAI_API_KEY="local-only",
               OPENAI_BASE_URL=f"http://127.0.0.1:{port}/v1", NO_PROXY="127.0.0.1")
    env.pop("TMUX", None)

    def tmux(*args, check=True):
        return subprocess.run(
            ["tmux", "-u", "-S", str(home / "tmux.sock"), "-f", "/dev/null", *args],
            cwd=home, env=env, check=check, capture_output=True, text=True, timeout=5,
        ).stdout

    def wait_for(*expected, height=None):
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            pane = tmux("capture-pane", "-p", check=False)
            if (height is None or len(pane.splitlines()) == height) and all(part in pane for part in expected):
                return pane
            time.sleep(0.04)
        raise AssertionError(f"Missing {expected} in terminal:\n{pane}")

    def keys(*args):
        tmux("send-keys", *args)

    def submit(sql, expected):
        keys("C-u")
        keys("-l", sql)
        keys("Enter")
        wait_for(expected)

    def start(directory):
        tmux("new-session", "-d", "-s", "test", "-x", "100", "-y", "30",
             "-c", str(directory), "exec " + binary)
        wait_for("Choose a database", "PostgreSQL", "SQLite")
        keys("3")
        wait_for("Connect to SQLite")

    try:
        start(home)
        submit("replay.db", "Save this connection?")
        keys("y")
        wait_for("SQL composer")
        submit("CREATE TABLE sample(name TEXT)", "0 rows affected")
        submit("INSERT INTO sample VALUES ('private-row')", "1 row affected")
        submit("SELECT * FROM missing_table", "no such table")
        keys("C-u", "SELECT name", "C-j", "FROM sample", "Enter")
        wait_for("1 row", "private-row")
        tmux("resize-window", "-x", "46", "-y", "14")
        wait_for("SQL composer", "private-row", "Enter run", height=14)
        tmux("resize-window", "-x", "22", "-y", "8")
        wait_for("Resize to", height=8)
        keys("C-u", "DROP TABLE sample", "Enter")
        tmux("resize-window", "-x", "100", "-y", "30")
        wait_for("Ctrl+J", "private-row", "SELECT name", height=30)
        keys("C-u")
        tmux("set-buffer", "SELECT hex('a\tb') AS pasted")
        tmux("paste-buffer", "-p")
        keys("Enter")
        wait_for("610962")
        print("SQLite session, error recovery, multiline SQL and resize passed")

        keys("Tab")
        wait_for("Question")
        submit("First name?", "Generated SQL")
        wait_for("SELECT name FROM sample", "Local test response.")
        keys("C-u", "C-e")
        wait_for("Generate SQL before executing")
        submit("Try a write", "DROP TABLE sample")
        keys("C-e")
        wait_for("Generated SQL must start")
        keys("Tab")
        submit("SELECT upper('sentinel') AS answer", "SENTINEL")
        wait_for("1 row", "answer")
        keys("Tab")
        submit("First name?", "SELECT name FROM sample")
        if "private-row" in wait_for("Ctrl+E", "Review SQL"):
            raise AssertionError("Generated SQL ran before review")
        keys("C-e")
        wait_for("1 row", "private-row")
        keys("Tab")
        wait_for("SENTINEL", "SQL composer")
        keys("Tab")
        wait_for("private-row", "Generated SQL")
        print("Local Ask AI preview, invalidation, write rejection and execution passed")

        keys("C-c")
        deadline = time.monotonic() + 5
        while tmux("list-sessions", check=False):
            if time.monotonic() > deadline:
                raise AssertionError("Ctrl+C did not close DBTerm")
            time.sleep(0.05)
        if "private-row" in (home / "debug.log").read_text():
            raise AssertionError("Debug logging included query text or row data")
        other = home / "other"
        other.mkdir()
        start(other)
        wait_for("replay.db")
        keys("Enter")
        wait_for("Save this connection?")
        keys("n")
        wait_for("SQL composer")
        submit("SELECT name FROM sample", "private-row")
        print("Quit, debug log and saved connection passed")

        keys("F2")
        wait_for("Import CSV", "Taipei bike share", "Air quality", "Local CSV path")
        keys("j", "Enter")
        wait_for("Create customers", "10 rows", "Int PK", "Create all 4 tables")
        keys("Tab")
        wait_for("Create books", "12 rows")
        keys("F1")
        wait_for("Rename column", "First/last sample")
        keys("q", "Escape")
        wait_for("Import CSV")
        keys("q")
        wait_for("SQL composer", "SELECT name FROM sample")
        submit("SELECT * FROM customers", "no such table")
        keys("C-u", "F2", "2")
        wait_for("Create customers")
        keys("Enter")
        wait_for("Imported into", "order_items", "37", 'SELECT * FROM "customers"')
        submit("SELECT COUNT(*) FROM orders WHERE status = 'completed'", "17")
        print("Example preview, cancellation, keyboard help and bookshop import passed")

        source = home / "hjkl 台北.csv"
        source.write_text('id,code,note\n1,007,"river, north"\n2,012,\n', encoding="utf-8")
        keys("F2", "i", "~/hjkl", "Tab")
        wait_for("hjkl 台北.csv")
        keys("Enter")
        wait_for("Review CSV", "Create hjkl 台北", "river, north", "Text?")
        keys("r", "C-u", "rides", "Enter", "p", "j", "c", "C-u", "tag", "Enter")
        keys("G", "$")
        wait_for("Create rides", "Int PK", "tag", "012", "NULL", "Sample 2/2")
        keys("g", "g", "0")
        wait_for("Sample 1/2", "river, north")
        source.write_text("id,tag,note\n3,019,new\n2,015,conflict\n", encoding="utf-8")
        keys("Enter")
        wait_for("Imported into", "rides", "SELECT COUNT(*) FROM orders")
        submit("SELECT tag, note FROM rides WHERE id = 1", "river, north")
        wait_for("007")
        keys("F2", "i", "~/hjkl", "Tab", "Enter")
        wait_for("Create hjkl 台北")
        keys("r", "C-u", "rides", "Enter", "a")
        wait_for("Append rides", "Append by column name", "a create")
        keys("Enter")
        wait_for("record 3", "UNIQUE")
        keys("q")
        submit("SELECT group_concat(id) AS ids FROM (SELECT id FROM rides ORDER BY id)", "1,2")
        if "1,2,3" in wait_for("1,2"):
            raise AssertionError("Failed CSV append inserted a partial batch")
        print("Path completion, schema edits, snapshot and failed append rollback passed")
    finally:
        tmux("kill-server", check=False)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory, HTTPServer(("127.0.0.1", 0), Responses) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        smoke(shlex.quote(str(Path(sys.argv[1]).resolve())), Path(directory), server.server_port)
        server.shutdown()
