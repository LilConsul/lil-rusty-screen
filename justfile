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

# Open the theme editor, for example: just editor --data target/data --fake
editor *args:
    cargo run -p lrs-editor -- {{args}}

# Send a command to the running monitor, for example: just channel redraw
channel *args:
    cargo run --quiet -p lrs-control --example channel -- {{args}}

# Run every check that CI runs
check: lint test

# Check formatting and run clippy
lint:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Run the tests
test:
    cargo test --workspace --locked

# Write the tables, examples and screenshots of docs/components and docs/themes again
docs:
    cargo test -p lrs-theme --test component_docs --test theme_docs --locked -- --ignored

# Format the code
fmt:
    cargo fmt --all

# Build the optimized programs
build:
    cargo build --workspace --release --locked

# Make the installer and the portable zip in target/installer. Needs Inno Setup
package:
    ./installer/package.ps1

# Open a pull request with a new version: patch, minor, major or a number. Merging it releases it
bump version:
    ./tools/bump.ps1 {{version}}

# Release the version that main has now, if it was not released yet
[confirm("This publishes a release of main for everybody. Continue? (y/N)")]
release:
    ./tools/release.ps1

# Set up git hooks and the commit template, once after cloning
setup:
    prek install
    git config --local commit.template .gitmessage
