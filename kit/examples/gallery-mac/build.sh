#!/bin/sh
# Build the kit gallery and the Objective-C host that owns its window.
set -eu
cd "$(dirname "$0")/../../.."
nice -n 10 cargo build -j 4 -p secant-kit --example gallery_host
# Replace rather than write into a binary that may be running.
rm -f target/gallery-host
clang -fobjc-arc -O1 -Wall -Wno-deprecated-declarations \
  kit/examples/gallery-mac/host.m \
  -framework Cocoa -framework QuartzCore -framework Metal \
  -Ltarget/debug/examples -lgallery_host -Wl,-rpath,@executable_path/debug/examples \
  -o target/gallery-host
echo "built target/gallery-host"
