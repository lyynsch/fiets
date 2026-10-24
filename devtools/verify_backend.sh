#!/usr/bin/env bash
# Runs the Rust backend checks (the workspace: src-tauri and crates/) that must pass for the
# build to succeed.
# Usage: devtools/verify_backend.sh   (works from any directory)
set -euo pipefail

cd "$(dirname "$0")/.."

step() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }
fail() { printf '\n\033[1;31m%s\033[0m\n' "$*" >&2; exit 1; }

step "preflight"
command -v cargo >/dev/null || fail "cargo not found. Install Rust via https://rustup.rs"

# Tauri (webkit/gtk) and btleplug (dbus) link against system libraries on Linux.
if [[ "$(uname -s)" == "Linux" ]]; then
    command -v pkg-config >/dev/null || fail "pkg-config not found."
    missing=()
    for lib in webkit2gtk-4.1 gtk+-3.0 libsoup-3.0 javascriptcoregtk-4.1 dbus-1; do
        pkg-config --exists "$lib" || missing+=("$lib")
    done
    if ((${#missing[@]})); then
        fail "Missing system libraries: ${missing[*]}
See https://v2.tauri.app/start/prerequisites/#linux, e.g. on Fedora:
  sudo dnf install webkit2gtk4.1-devel libsoup3-devel gtk3-devel dbus-devel openssl-devel"
    fi
fi
echo "ok"

# Only the app layer (lib.rs, app/, commands/) may use Tauri or import from app/ and commands/.
# `(app|commands)::` also catches grouped imports such as `use crate::{\n    app::...}`.
# The crates under crates/ can't import the app crate at all; they must not depend on Tauri.
step "layering"
if grep -rnE '\btauri\b|\b(app|commands)::' src-tauri/src/{bluetooth,ride}; then
    fail "bluetooth/ and ride/ must not use tauri or import from app/ or commands/."
fi
if grep -rnE '\btauri\b' crates/; then
    fail "crates/ (velo-ftms, velo-workout) must not use or depend on tauri."
fi
echo "ok"

step "cargo check"
cargo check --all-targets --locked

# Lints denied in the root Cargo.toml ([workspace.lints.clippy]) fail this step; other warnings
# don't.
step "cargo clippy"
cargo clippy --all-targets --locked

step "cargo test"
cargo test --locked

printf '\n\033[1;32mBackend checks passed.\033[0m\n'
