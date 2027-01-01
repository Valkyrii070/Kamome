#!/usr/bin/env bash
# Builds Kamome and installs it for this user only (no sudo), so it shows up
# among your apps. Run it again to update. To remove:
#   rm ~/.local/bin/kamome ~/.local/share/applications/io.github.valkyrii070.Kamome.desktop \
#      ~/.local/share/icons/hicolor/scalable/apps/io.github.valkyrii070.Kamome.svg
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release
install -Dm755 target/release/kamome "$HOME/.local/bin/kamome"
install -Dm644 data/io.github.valkyrii070.Kamome.svg \
  "$HOME/.local/share/icons/hicolor/scalable/apps/io.github.valkyrii070.Kamome.svg"
tmp_desktop="$(mktemp "${TMPDIR:-/tmp}/io.github.valkyrii070.Kamome.desktop.XXXXXX")"
trap 'rm -f "$tmp_desktop"' EXIT
# The full path, quoted, so it works when ~/.local/bin is not on PATH.
exec_path="$HOME/.local/bin/kamome"
escaped_exec="${exec_path//\\/\\\\}"
escaped_exec="${escaped_exec//\"/\\\"}"
awk -v exec_val="\"$escaped_exec\"" '
  /^Exec=kamome([[:space:]]|$)/ { sub(/^Exec=kamome/, "Exec=" exec_val) }
  { print }
' data/io.github.valkyrii070.Kamome.desktop > "$tmp_desktop"
install -Dm644 "$tmp_desktop" "$HOME/.local/share/applications/io.github.valkyrii070.Kamome.desktop"
gtk-update-icon-cache -q "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$HOME/.local/share/applications" 2>/dev/null || true
echo "Kamome is installed. Look for it among your apps."
