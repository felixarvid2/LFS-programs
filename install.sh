#!/bin/bash
# Install the built programs: cargo build --release --locked, and then
#   sudo ./install.sh          into /
#   ./install.sh "$PKG"        into a package (recipes/lfs-programs in the LFS repository)
set -euo pipefail
cd "$(dirname "$0")"
root="${1:-}"
bin="${CARGO_TARGET_DIR:-target}/release"

for p in programs/*/; do
    name=$(basename "$p")
    install -Dm755 "$bin/$name" "$root/usr/bin/$name"
    install -Dm644 -t "$root/usr/share/applications" "$p"data/*.desktop
    install -Dm644 -t "$root/usr/share/icons/hicolor/scalable/apps" "$p"data/*.svg
done

# The calculator in COSMIC's launcher.
ln -sf ai-calc "$root/usr/bin/ai-calc-launcher"
install -Dm644 programs/ai-calc/data/plugin.ron "$root/etc/pop-launcher/plugins/ai-calc/plugin.ron"

# The clipboard history remembers from login on, and opens with Super+V.
# COSMIC reads "custom" here until the user has a file of their own.
install -Dm644 system/ai-clipboard.service "$root/usr/lib/systemd/user/ai-clipboard.service"
install -Dm644 system/shortcuts.ron \
    "$root/usr/share/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom"

# Pictures and music open in these programs in COSMIC. A user's own choice,
# in ~/.config, comes first.
list=$(mktemp)
trap 'rm -f "$list"' EXIT
{
    echo "[Default Applications]"
    for d in programs/ai-viewer/data/*.desktop programs/ai-music/data/*.desktop; do
        sed -n 's/^MimeType=//p' "$d" | tr ';' '\n' | sed "/^$/d; s/\$/=$(basename "$d")/"
    done
} > "$list"
install -Dm644 "$list" "$root/etc/xdg/cosmic-mimeapps.list"
