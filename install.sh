#!/bin/sh
set -eu
cd "$(dirname "$0")"
bin=qedit
[ -f "$bin" ] || { cargo build --release; bin=target/release/qedit; }
data="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm755 "$bin" "$HOME/.local/bin/qedit"
install -Dm644 assets/qedit.svg "$data/icons/hicolor/scalable/apps/qedit.svg"
mkdir -p "$data/applications"
sed "s|^Exec=qedit|Exec=$HOME/.local/bin/qedit|" assets/qedit.desktop > "$data/applications/qedit.desktop"
echo "QEdit installed"
