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

# Remove ignored, reinstallable outputs and expired scratch files
clean:
    #!/bin/sh
    set -eu
    git config --no-includes --file .cleanup --list >/dev/null
    targets=$(git config --no-includes --file .cleanup --get-all clean.path) || test "$?" -eq 1
    printf '%s\n' "$targets" | while IFS= read -r target; do
        case "$target" in
            '') continue ;;
            /*|../*|*/../*|*/..|..|.|./*|*/./*) exit 1 ;;
            */) [ -d "$target" ] && [ ! -L "${target%/}" ] || continue ;;
            *) [ -f "$target" ] && [ ! -L "$target" ] || continue ;;
        esac
        git --literal-pathspecs clean -fdX -- "$target"
    done
    if [ -d .tmp ] && [ ! -L .tmp ] && git check-ignore -q -- .tmp/; then
        find .tmp -xdev -mindepth 1 -maxdepth 1 -type f -mtime +0 -ctime +0 \
            -exec git --literal-pathspecs clean -fX -- {} +
    fi

# Build or check the Blood port on this branch.
blood *args:
    just --justfile blood/justfile {{ args }}
