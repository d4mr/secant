#!/bin/sh
# Build the demo library and the Objective-C host that embeds it.
set -eu
cd "$(dirname "$0")/../.."
nice -n 10 cargo build -j 4 --example embed_demo
clang -fobjc-arc -O1 -Wall -Wno-deprecated-declarations \
  examples/host/host.m \
  -framework Cocoa -framework QuartzCore -framework Metal -framework Carbon \
  -Ltarget/debug/examples -lembed_demo -Wl,-rpath,@executable_path/debug/examples \
  -o target/host
echo "built target/host"
