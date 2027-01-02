set positional-arguments
set shell := ["sh", "-eu", "-c"]

default:
    @just --list

# Prepare development dependencies (fetch and verify locked Blood dependencies)
setup:
    blood pkg fetch

# Build the CLI into bin/tag-track
build:
    mkdir -p bin
    blood --frozen build -o bin/tag-track

# Run the CLI
run *args: build
    ./bin/tag-track {{ args }}

# Typecheck the package
typecheck:
    blood --frozen check

# Lint the package
lint:
    blood --frozen lint

# Run the unit tests
test:
    blood --frozen test --engine native --guard

# Run smoke tests against a built binary
smoke: build
    tests/cli-smoke.sh ./bin/tag-track
    python3 tests/release-and-fixture.py ./bin/tag-track
    python3 tests/spinner.py ./bin/tag-track
    python3 tests/shared-cache.py ./bin/tag-track

check: typecheck lint test smoke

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
