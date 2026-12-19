.PHONY: build dev clean audit check smoke verify integration verify-container

# Let rustup read rust-toolchain.toml even when the shell sets a default.
unexport RUSTUP_TOOLCHAIN
TARGET := $(or $(CARGO_TARGET_DIR),target)

build:
	cargo build --release --locked
	cp "$(TARGET)/release/dbterm" dbterm

dev:
	DEBUG=1 cargo run --locked

clean:
	cargo clean
	$(RM) dbterm

audit:
	cargo audit --deny warnings

check:
	cargo fmt --all -- --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked

smoke:
	cargo build --locked
	python3 scripts/smoke.py "$(TARGET)/debug/dbterm"

verify: audit check smoke

integration:
	cargo test --locked -- --ignored

verify-container:
	MYSQL_PORT=0 POSTGRES_PORT=0 docker compose -p dbterm-verify --profile verify up --build --attach verify --exit-code-from verify
