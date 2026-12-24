set windows-shell := ["pwsh", "-NoLogo", "-NoProfile", "-Command"]

# Show available commands
default:
    @just --list

# Run the program, for example: just run --fake
run *args:
    cargo run -- {{args}}

# Run the background monitor, for example: just monitor --data target/data --fake
monitor *args:
    cargo run --bin lil-rusty-screen-monitor -- {{args}}

# Run every check that CI runs
check: lint test

# Check formatting and run clippy
lint:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Run the tests
test:
    cargo test --workspace --locked

# Format the code
fmt:
    cargo fmt --all

# Build the optimized program
release:
    cargo build --release --locked

# Set up git hooks and the commit template, once after cloning
setup:
    prek install
    git config --local commit.template .gitmessage
