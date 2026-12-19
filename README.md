# DBTerm

DBTerm is a terminal SQL client for MySQL, PostgreSQL, and SQLite. Run queries,
browse results, and review SQL suggestions without leaving the keyboard.

## Try SQLite

Use the [development container](.devcontainer/devcontainer.json) or install
Rust with rustup. On Linux, install a C compiler, pkg-config, and OpenSSL
development headers. DBTerm builds SQLite from source.

```sh
cargo run --locked
```

1. Press **3** for SQLite.
2. Press **Ctrl+U**, type `:memory:`, and press **Enter**.
3. Press **N** to skip saving the connection.
4. Type `SELECT 'Taipei' AS city, 6 * 7 AS answer` and press **Enter**.

The table shows **Taipei** and **42**. DBTerm keeps the same connection until
you quit. Temporary tables, open transactions, and in-memory databases survive
between queries.

To build a release binary in the repository root, run `make build` and then
`./dbterm`. To install it on your path, run `cargo install --locked --path .`.

## Connect to a database

Select an engine with the arrow keys and **Enter**, or press its number.
Edit the template or press **Ctrl+U** to replace it.

| Key | Engine | Local example |
| --- | --- | --- |
| **1** | MySQL | `dbterm:dbterm@tcp(127.0.0.1:3306)/my_db` |
| **1** | MySQL URL | `mysql://dbterm:dbterm@127.0.0.1:3306/my_db` |
| **2** | PostgreSQL | `postgres://dbterm:dbterm@127.0.0.1:5432/demo?sslmode=disable` |
| **3** | SQLite | `./database.db` or `:memory:` |

For local development, start both servers with `docker compose up -d --wait db postgres`.
The examples use test credentials on loopback. Stop them with `docker compose stop`.
Set `MYSQL_PORT` or `POSTGRES_PORT` before startup to change the published ports.
For servers configured with trusted certificates, use `?tls=true` on MySQL
or `?sslmode=require` on PostgreSQL.

**Save this connection?** defaults to **No**. Press **Y** to remember the
last template for that engine in `~/.dbterm/config.yaml`. DBTerm removes
network passwords and resolves local SQLite paths to absolute paths. It skips
saving unsupported URI options. Use `dbterm --config PATH` for a separate file.

## Keyboard controls

| Keys | Action |
| --- | --- |
| **Enter** | Run SQL or request an AI suggestion |
| **Ctrl+J** | Insert a newline |
| **Ctrl+U** | Clear the current editor |
| **Tab** | Switch between SQL and Ask AI |
| **Page Up**, **Page Down** | Scroll result rows |
| **Alt+Left**, **Alt+Right** or **Alt+H**, **Alt+L** | Scroll result columns |
| **Alt+Up**, **Alt+Down** or **Alt+K**, **Alt+J** | Scroll generated SQL and its explanation |
| **Ctrl+E** | Run the reviewed suggestion in Ask AI |
| **Esc** | Return to engine selection while editing a URI, otherwise quit |
| **Ctrl+C** | Quit from any screen |

DBTerm resizes with your terminal or tmux pane. Below 28 columns or 11 rows,
it waits for more space before accepting edits or running queries.

Manual SQL can change data. A batch displays the last statement's result.
The table holds up to 10,000 rows or 8 MiB of cells per result. **Truncated**
means more data was available. Use a filter or pagination to inspect it.

## Ask AI

Set `OPENAI_API_KEY` before starting DBTerm. Press **Tab**, type a question,
and press **Enter**. DBTerm sends the SQL dialect, schema, and question to
the OpenAI Responses API. It excludes result rows and connection credentials.
Schema definitions can contain sensitive names, defaults, and view definitions.

| Optional setting | Default |
| --- | --- |
| `OPENAI_MODEL` | `gpt-5.5` |
| `OPENAI_BASE_URL` | `https://api.openai.com/v1` |

Review the preview before pressing **Ctrl+E**. Editing the question clears
the suggestion. DBTerm accepts one read-only `SELECT`, `WITH`, or `EXPLAIN`
and checks it against the selected dialect. Finish any manual transaction
first. The network drivers roll back a read-only transaction after execution.
SQLite checks the prepared statement's read-only flag.

Use a database account with the minimum permissions you need. SQL parsing
cannot determine every side effect of a database function.

## Reproduce the checks

With Make and Docker Compose v2 or later, run the same command as CI.

```sh
make verify-container
```

This builds the [pinned Rust image](.devcontainer/Dockerfile) and checks
`Cargo.lock` against the current RustSec advisory database. Vulnerabilities
and warnings both fail the build. It then runs rustfmt, Clippy, the Rust
tests, and a private tmux session.
The [terminal replay](scripts/smoke.py) exercises SQLite, resize, query errors,
saving and reopening a database, and a local Responses API fixture.
The final two tests use real MySQL and PostgreSQL servers. The verification
project uses separate containers and random loopback ports. Compose stops
the services on completion and retains the Cargo cache for subsequent runs.
The audit needs network access on each run. No API key or existing database
is required.

The container includes cargo-audit. For local verification outside Docker,
install the same version with `cargo install --locked --version 0.22.2 cargo-audit`.

| Local command | Purpose |
| --- | --- |
| `make dev` | Run with operation names and outcomes in `debug.log` |
| `make audit` | Check the locked dependencies with `cargo audit --deny warnings` |
| `make check` | Check formatting, lint, and run tests without external servers |
| `make verify` | Run the audit, checks, and terminal replay with Python 3 and tmux |
| `make integration` | Run the database tests with `DBTERM_TEST_MYSQL` and `DBTERM_TEST_POSTGRES` set to test connections |
| `make clean` | Remove local build outputs |

Rustup reads [rust-toolchain.toml](rust-toolchain.toml). Cargo uses the
checked-in lockfile. The container pins the Rust image, Debian package
snapshot, and database image digests.
