#!/bin/sh
# Build the off-screen display helper.
set -eu
cd "$(dirname "$0")/../.."
mkdir -p target
clang -fobjc-arc -O1 -Wall tools/vdisplay/vdisplay.m -framework Cocoa -framework CoreGraphics -o target/vdisplay
echo "built target/vdisplay"
