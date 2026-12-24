#!/bin/sh
# Build the translucent-window demo and the Objective-C host that owns its windows.
set -eu
cd "$(dirname "$0")/../.."
nice -n 10 cargo build -j 4 --example depth_demo
# A running target/depth keeps its old file: replace it rather than write
# into it.
rm -f target/depth
clang -fobjc-arc -O1 -Wall -Wno-deprecated-declarations \
  examples/depth/host.m \
  -framework Cocoa -framework QuartzCore -framework Metal \
  -Ltarget/debug/examples -ldepth_demo -Wl,-rpath,@executable_path/debug/examples \
  -o target/depth
echo "built target/depth"
