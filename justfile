set positional-arguments

default:
    @just --list

# Prepare development dependencies
setup:
    rustup component add clippy rustfmt llvm-tools-preview
    command -v cargo-llvm-cov >/dev/null || cargo install --locked cargo-llvm-cov
    cargo fetch --locked

# Run the CLI
run *args:
    cargo run --bin tag-track -- "$@"

# Run the CLI in agent mode
run-ai *args:
    AGENT=1 cargo run --bin tag-track -- "$@"

# Run the tests
test:
    mkdir -p .tmp
    cargo test --all-targets

fmt:
    cargo fmt --package tag-track-cli

lint:
    cargo fmt --package tag-track-cli -- --check
    cargo clippy --all-targets -- -D warnings

coverage:
    mkdir -p .tmp
    cargo llvm-cov --all-targets --fail-under-lines 90

check: lint test coverage

build:
    cargo build --release --bin tag-track
    mkdir -p bin
    cp target/release/tag-track bin/tag-track
