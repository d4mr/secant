#!/bin/sh
# Run a Secant program and see each saved edit in it at once, state kept:
#
#   tools/dev.sh <example or binary> [-p <package>] [-- <its arguments>]
#
# Works from any workspace that uses Secant: call it by its path. Nothing
# has to be installed but Rust and Xcode's command line tools.
# docs/guide/hot-reload.md says what it can and cannot do.
set -eu
here="$(cd "$(dirname "$0")" && pwd -P)"
exec cargo run --quiet --release --manifest-path "$here/dev/Cargo.toml" -- "$@"
