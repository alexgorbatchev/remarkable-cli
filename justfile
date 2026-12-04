set dotenv-load := false
set positional-arguments

default:
    @just --list

# Prepare development dependencies
setup:
    rustup component add clippy rustfmt llvm-tools-preview
    command -v cargo-llvm-cov >/dev/null || cargo install --locked cargo-llvm-cov
    cargo fetch --locked

run *args:
    cargo run --bin remarkable -- "$@"

run-ai *args:
    AGENT=1 cargo run --bin remarkable -- "$@"

fmt:
    cargo fmt --package remarkable-cli

test:
    cargo test --all-targets

lint:
    cargo clippy --all-targets -- -D warnings

coverage:
    cargo llvm-cov --all-targets --fail-under-lines 90

check:
    cargo fmt --package remarkable-cli -- --check
    cargo clippy --all-targets -- -D warnings
    cargo test --all-targets
    cargo llvm-cov --all-targets --fail-under-lines 90

build:
    cargo build --release --bin remarkable
    mkdir -p bin
    cp target/release/remarkable bin/remarkable

# Manual cloud/tablet workflow; every write goes through bin/remarkable.
native-import-check *args: build
    bun install --no-env-file --cwd scripts/native-import-check --frozen-lockfile
    bun --no-env-file scripts/native-import-check/runCheck.ts "$@"

native-import-recheck *args: build
    bun install --no-env-file --cwd scripts/native-import-check --frozen-lockfile
    bun --no-env-file scripts/native-import-check/recheckPageIdentity.ts "$@"

native-import-typecheck:
    bun install --no-env-file --cwd scripts/native-import-check --frozen-lockfile
    bun run --no-env-file --cwd scripts/native-import-check typecheck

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
