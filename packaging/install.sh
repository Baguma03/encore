#!/bin/sh
# Installs Encore for the current user from an unpacked release tarball:
#   ~/.local/bin/encore
#   ~/.local/share/applications/encore.desktop
#   ~/.local/share/icons/hicolor/<size>/apps/encore.png (and scalable/apps/encore.svg)
# XDG_DATA_HOME, when set, takes the place of ~/.local/share.
# The desktop entry runs the binary by its absolute path, so the launcher
# works even when ~/.local/bin is not on PATH. No root access is needed.
#
# Usage: ./install.sh            install or update
#        ./install.sh --uninstall remove the installed files
set -eu

here=$(cd "$(dirname "$0")" && pwd)
bin_dir="$HOME/.local/bin"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
app_dir="$data_dir/applications"
icon_dir="$data_dir/icons/hicolor"
bin="$bin_dir/encore"
desktop="$app_dir/encore.desktop"
# Relative to the hicolor folder, both in the archive and where they are installed.
icons="16x16/apps/encore.png 24x24/apps/encore.png 32x32/apps/encore.png
48x48/apps/encore.png 64x64/apps/encore.png 128x128/apps/encore.png
256x256/apps/encore.png 512x512/apps/encore.png scalable/apps/encore.svg"

refresh_menu() {
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$app_dir" >/dev/null 2>&1 || true
    fi
}

# Desktops look for new icons when the time of the theme folder changes. A cache file is
# only brought up to date, never created.
refresh_icons() {
    touch -c "$icon_dir" 2>/dev/null || true
    if [ -f "$icon_dir/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$icon_dir" >/dev/null 2>&1 || true
    fi
}

usage() {
    echo "Usage: $0 [--uninstall]"
}

uninstall() {
    for f in "$bin" "$desktop"; do
        if [ -e "$f" ]; then
            rm -f "$f"
            echo "Removed $f"
        else
            echo "Not installed: $f"
        fi
    done

    removed=
    for i in $icons; do
        if [ -e "$icon_dir/$i" ]; then
            rm -f "$icon_dir/$i"
            removed=1
        fi
    done
    if [ -n "$removed" ]; then
        echo "Removed the icon from $icon_dir"
    else
        echo "Not installed: the icon in $icon_dir"
    fi

    refresh_menu
    refresh_icons
    echo "Encore is uninstalled. Settings and downloaded files in ~/.config/encore and ~/.local/share/encore are kept."
}

install_encore() {
    set -- encore encore.desktop
    for i in $icons; do
        set -- "$@" "icons/hicolor/$i"
    done
    for f in "$@"; do
        if [ ! -f "$here/$f" ]; then
            echo "Error: $here/$f is missing; run this script from the unpacked release archive." >&2
            exit 1
        fi
    done

    mkdir -p "$bin_dir" "$app_dir"

    # Copy to a temporary name and rename, so a running copy is not overwritten in place.
    cp "$here/encore" "$bin.tmp.$$"
    chmod 755 "$bin.tmp.$$"
    mv -f "$bin.tmp.$$" "$bin"
    echo "Installed $bin"

    # Desktop entry Exec values are quoted; ", `, $ and \ are escaped inside the quotes.
    # In a sed replacement \ and & are special, so they are escaped once more.
    exec_path=$(printf '%s' "$bin" | sed -e 's/[\\"`$]/\\&/g' -e 's/[\\&]/\\&/g')
    sed "s|^Exec=.*|Exec=\"$exec_path\"|" "$here/encore.desktop" > "$desktop.tmp.$$"
    chmod 644 "$desktop.tmp.$$"
    mv -f "$desktop.tmp.$$" "$desktop"
    echo "Installed $desktop"

    for i in $icons; do
        mkdir -p "$icon_dir/${i%/*}"
        cp "$here/icons/hicolor/$i" "$icon_dir/$i.tmp.$$"
        chmod 644 "$icon_dir/$i.tmp.$$"
        mv -f "$icon_dir/$i.tmp.$$" "$icon_dir/$i"
    done
    echo "Installed the icon in $icon_dir"

    refresh_menu
    refresh_icons

    case ":${PATH:-}:" in
        *":$bin_dir:"*) ;;
        *) echo "Note: $bin_dir is not on PATH. The applications menu entry works regardless; to run 'encore' from a terminal, add $bin_dir to PATH." ;;
    esac
    echo "Encore is installed. Start it from the applications menu or run: $bin"
}

case "${1:-}" in
    "") install_encore ;;
    --uninstall) uninstall ;;
    -h | --help) usage ;;
    *) usage >&2; exit 2 ;;
esac
