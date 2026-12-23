#!/bin/bash
# Install the calendar that build.sh made:
#   sudo ./install.sh          into /
#   ./install.sh "$PKG"        into a package (recipes/ai-calendar in the LFS repository)
set -euo pipefail
cd "$(dirname "$0")"
root="${1:-}"
data=ai-calendar/data

install -Dm755 build/ai-calendar "$root/usr/bin/ai-calendar"
install -Dm644 -t "$root/usr/share/applications" $data/*.desktop
install -Dm644 -t "$root/usr/share/icons/hicolor/scalable/apps" $data/*.svg
# Looks for reminders each minute. Turned on with
#   systemctl --user enable --now ai-calendar-remind.timer
install -Dm644 -t "$root/usr/lib/systemd/user" $data/ai-calendar-remind.{service,timer}
