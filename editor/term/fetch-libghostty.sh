#!/bin/zsh
# Fetch and build libghostty-vt at a pinned commit, into the Cargo
# target directory. Nothing in the Cargo build downloads anything: run this
# once, by hand, before building the terminal binding.
#
#   CARGO_TARGET_DIR="$PWD/target" editor/term/fetch-libghostty.sh
#
# Needs Zig 0.17.x on PATH (libghostty-vt's build.zig.zon requires 0.17;
# 0.16 and 0.18 fail). Not installed by this script.
#
# Layout under $CARGO_TARGET_DIR/libghostty/:
#   src/        the ghostty checkout at $GHOSTTY_COMMIT
#   zig-cache/  Zig's local cache          (--cache-dir)
#   zig-global/ Zig's package cache        (ZIG_GLOBAL_CACHE_DIR; the 5
#               packages libghostty-vt depends on are fetched here, once)
#   install/    lib/libghostty-vt.a, include/ghostty/vt.h, ...
#               and ghostty-commit, the commit it was built from; the
#               secant-term build script checks it against GHOSTTY_COMMIT
#
# Idempotent: with the pinned commit already built it only says so. The
# target directory is disposable; after `cargo clean`, run this again.

set -euo pipefail

# The pin lives in GHOSTTY_COMMIT beside this script (tag vt-1.0.1,
# 2026-11-11: the first patch release of the stable C ABI); build.rs reads
# the same file.
GHOSTTY_COMMIT=$(<"${0:A:h}/GHOSTTY_COMMIT")
GHOSTTY_REPO=https://github.com/ghostty-org/ghostty.git

: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR to the Cargo target directory}"
root="$CARGO_TARGET_DIR/libghostty"
stamp="$root/install/ghostty-commit"

if [[ -f "$stamp" && -f "$root/install/lib/libghostty-vt.a" && "$(<"$stamp")" == "$GHOSTTY_COMMIT" ]]; then
  print "libghostty-vt $GHOSTTY_COMMIT is already built under $root/install"
  exit 0
fi

if ! command -v zig >/dev/null; then
  print -u2 "zig not found: install Zig 0.17.x (for example from ziglang.org/download) and put it on PATH"
  exit 1
fi
case "$(zig version)" in
  0.17.*) ;;
  *) print -u2 "libghostty-vt needs Zig 0.17.x, found $(zig version)"; exit 1 ;;
esac

avail_gb=$(df -g "$CARGO_TARGET_DIR" | awk 'NR==2 {print $4}')
if (( avail_gb < 20 )); then
  print -u2 "only ${avail_gb} GB free under $CARGO_TARGET_DIR; stopping (need 20 GB)"
  exit 1
fi

mkdir -p "$root"
if [[ ! -d "$root/src/.git" ]]; then
  git init -q "$root/src"
  git -C "$root/src" remote add origin "$GHOSTTY_REPO"
fi
if [[ "$(git -C "$root/src" rev-parse -q --verify HEAD 2>/dev/null || true)" != "$GHOSTTY_COMMIT" ]]; then
  git -C "$root/src" fetch -q --depth 1 origin "$GHOSTTY_COMMIT"
  git -C "$root/src" checkout -q --detach FETCH_HEAD
fi
[[ "$(git -C "$root/src" rev-parse HEAD)" == "$GHOSTTY_COMMIT" ]]

cd "$root/src"
ZIG_GLOBAL_CACHE_DIR="$root/zig-global" nice -n 10 zig build \
  -Demit-lib-vt=true \
  -Demit-xcframework=false \
  -Dapp-runtime=none \
  -Doptimize=ReleaseFast \
  --cache-dir "$root/zig-cache" \
  --prefix "$root/install"

print "$GHOSTTY_COMMIT" > "$stamp"
print "built: $root/install/lib/libghostty-vt.a"
print "headers: $root/install/include/ghostty/vt.h"
