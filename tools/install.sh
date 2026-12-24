#!/bin/sh
# Builds the program and puts it into the menu of the desktop, for this user only.
# It needs no root.
#
#   sh tools/install.sh            install, or update an installed one
#   sh tools/install.sh --remove   remove it; settings stay
set -eu
cd "$(dirname "$0")/.."

name=docker-service-gui
id=local.lab.DockerServiceGui
data=${XDG_DATA_HOME:-$HOME/.local/share}
program=$HOME/.local/bin/$name
launcher=$data/applications/$id.desktop
icon=$data/icons/hicolor/scalable/apps/$id.svg

case "${1:-}" in
  "") ;;
  --remove)
    timers=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
    if ls "$timers/$name"-*.timer >/dev/null 2>&1; then
      echo "Tasks of the schedule still start this program. Delete them in the window first." >&2
      exit 1
    fi
    rm -f "$program" "$launcher" "$icon"
    echo "Removed. Settings stay in ${XDG_CONFIG_HOME:-$HOME/.config}/$name"
    exit
    ;;
  *)
    sed -n '2,6s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac

if ! command -v cargo >/dev/null; then
  echo "Rust is missing, see https://rustup.rs" >&2
  exit 1
fi
if ! pkg-config --exists gtk4 libadwaita-1 vte-2.91-gtk4; then
  echo "Libraries are missing. On Debian:" >&2
  echo "  sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libvte-2.91-gtk4-dev" >&2
  exit 1
fi

cargo build --release --locked
install -D -m 755 "target/release/$name" "$program"
install -D -m 644 "data/$id.svg" "$icon"
mkdir -p "$(dirname "$launcher")"
cat >"$launcher" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Docker Services
Comment=Shows and manages Docker on this machine
Exec="$program"
Icon=$id
Terminal=false
Categories=Development;System;
Keywords=container;image;compose;
DESKTOP
echo "Installed: $program"
echo "It is in the menu as Docker Services."
