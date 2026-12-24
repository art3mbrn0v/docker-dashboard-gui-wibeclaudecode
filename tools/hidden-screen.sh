#!/bin/sh
# Runs a command whose windows open on an invisible screen instead of the desktop, so
# tests neither disturb the user nor depend on which window happens to be in front.
#
#   sh tools/hidden-screen.sh cargo test --test window -- --ignored
#
# The screen is a second GNOME Shell with folders and a message bus of its own; it cannot
# reach the settings or the session of the user. Everything ends with the command.
set -eu

if [ "${1:-}" != "--inside" ]; then
  if ! command -v gnome-shell >/dev/null || ! command -v dbus-run-session >/dev/null; then
    echo "No GNOME Shell here: the windows open on the desktop" >&2
    exec "$@"
  fi
  target=$(cd "$(dirname "$0")/.." && pwd)/target
  mkdir -p "$target"
  dir=$(mktemp -d "$target/hidden-screen.XXXXXX")
  trap 'rm -rf "$dir"' EXIT
  # A bus that starts no services: no keyring, no portals, no calendars.
  cat >"$dir/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=$dir</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
  code=0
  dbus-run-session --config-file="$dir/bus.conf" -- sh "$0" --inside "$dir" "$@" || code=$?
  exit "$code"
fi

dir=$2
shift 2
# The big screen has room for all test windows side by side: a covered window is not drawn.
env -u DISPLAY -u WAYLAND_DISPLAY \
  XDG_RUNTIME_DIR="$dir" XDG_CONFIG_HOME="$dir/config" XDG_DATA_HOME="$dir/data" \
  XDG_CACHE_HOME="$dir/cache" XDG_STATE_HOME="$dir/state" GSETTINGS_BACKEND=memory \
  DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
  gnome-shell --headless --no-x11 --virtual-monitor 6000x3200 --wayland-display screen \
  >"$dir/shell.log" 2>&1 &
shell=$!
trap 'kill "$shell" 2>/dev/null || true; wait "$shell" 2>/dev/null || true' EXIT

tries=0
until [ -S "$dir/screen" ]; do
  tries=$((tries + 1))
  if [ "$tries" -gt 100 ] || ! kill -0 "$shell" 2>/dev/null; then
    echo "The invisible screen did not start:" >&2
    tail -n 20 "$dir/shell.log" >&2
    exit 1
  fi
  sleep 0.1
done
# Without its bus the accessibility layer of GTK only prints warnings.
env -u DISPLAY GDK_BACKEND=wayland WAYLAND_DISPLAY="$dir/screen" GSETTINGS_BACKEND=memory \
  GTK_A11Y=none "$@"
