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
if grep -rnE '\btauri\b|\b(app|commands|ipc)::' src-tauri/src/{bluetooth,ride}; then
    fail "bluetooth/ and ride/ must not use tauri or import from app/, commands/ or ipc/."
fi
# The wire types live in ipc/ alone (AppError serializes itself), so a domain type never goes
# over the wire as it is. fiets-store's serde is for its stored formats, fiets-intervals' for
# intervals.icu's JSON, not the wire.
if grep -rnwE 'serde|Serialize|Deserialize' src-tauri/src crates/fiets-ftms crates/fiets-workout \
        | grep -vE '^src-tauri/src/(ipc/|app/error\.rs)' | grep -v 'serde_json'; then
    fail "Only src-tauri/src/ipc/ may use serde; fiets-ftms and fiets-workout must not."
fi
if grep -rnE '\btauri\b' crates/; then
    fail "crates/ (fiets-cloud, fiets-ftms, fiets-intervals, fiets-store, fiets-workout) must not use or depend on tauri."
fi
# fiets-intervals knows intervals.icu, nothing of the app's devices, workouts or database:
# workouts cross as .zwo text, rides as FIT files.
if grep -rnE '\bfiets[-_](ftms|store|workout)\b' crates/fiets-intervals; then
    fail "crates/fiets-intervals must not use or depend on fiets-ftms, fiets-store or fiets-workout."
fi
# fiets-cloud moves named files to and from the rider's storage, nothing more: what is in them
# is fiets-store's.
if grep -rnE '\bfiets[-_](ftms|intervals|store|workout)\b' crates/fiets-cloud; then
    fail "crates/fiets-cloud must not use or depend on the other fiets crates."
fi
# Only fiets-intervals and fiets-cloud talk HTTP.
if grep -rnw reqwest --include='*.rs' --include=Cargo.toml src-tauri crates \
        | grep -vE '^crates/fiets-(intervals|cloud)/'; then
    fail "Only crates/fiets-intervals and crates/fiets-cloud may use reqwest."
fi
# fiets-store is the only code that knows SQL. It doesn't use Bluetooth either.
if grep -rnw rusqlite --include='*.rs' --include=Cargo.toml src-tauri crates \
        | grep -v '^crates/fiets-store/'; then
    fail "Only crates/fiets-store may use rusqlite."
fi
if grep -rnE '\bfiets[-_]ftms\b' crates/fiets-store; then
    fail "crates/fiets-store must not use or depend on fiets-ftms."
fi
echo "ok"

step "cargo check"
cargo check --all-targets --locked

# Lints denied in the root Cargo.toml ([workspace.lints.clippy]) fail this step; other warnings
# don't.
step "cargo clippy"
cargo clippy --all-targets --locked
# The e2e server (src-tauri/src/e2e.rs) is built only with its feature, so lint it with it.
cargo clippy -p fiets --bins --examples --features e2e --locked

step "cargo test"
cargo test --locked

printf '\n\033[1;32mBackend checks passed.\033[0m\n'
