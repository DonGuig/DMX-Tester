#!/bin/bash
# Builds and runs DMX Tester on the Ubuntu VM. Called by run.sh from the Mac.
set -euo pipefail
cd "$(dirname "$0")/../.."
profile=${1:-debug}
export CARGO_TARGET_DIR=$HOME/DMX-Tester-linux-target

pkill -x dmx-tester || true # a running copy from a previous launch

echo "==> Building the front end"
(cd gui && npm install --no-audit --no-fund && npm run build)

echo "==> Building the app ($profile)"
flags=()
[ "$profile" = release ] && flags=(--release)
cargo build -p dmx-tester --features tauri/custom-protocol "${flags[@]}"

# prlctl exec runs outside the desktop session: point the app at it.
export XDG_RUNTIME_DIR=/run/user/$(id -u)
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
export WAYLAND_DISPLAY=wayland-0
export DISPLAY=:0
# WebKitGTK's DMA-BUF renderer often shows blank windows in VMs.
export WEBKIT_DISABLE_DMABUF_RENDERER=1

echo "==> Running"
exec "$CARGO_TARGET_DIR/$profile/dmx-tester"
