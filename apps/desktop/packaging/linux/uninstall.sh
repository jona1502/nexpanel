#!/bin/sh
# NexPanel: removes what install.sh installed. No root needed.
#
#   ./uninstall.sh [--prefix DIR]     (same --prefix as for install.sh)
#
# Removes only the known package files, the NexPanel autostart entry if it points at exactly this
# installation, and the then empty documentation folder. Settings (~/.config/nexpanel) and foreign
# files stay. A running NexPanel is not stopped.
set -eu

die() {
    printf 'uninstall.sh: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Aufruf: ./uninstall.sh [--prefix VERZEICHNIS]

Entfernt die mit install.sh installierten NexPanel-Dateien (kein sudo nötig).
  --prefix DIR   Zielpräfix wie bei der Installation, Standard: ~/.local
  -h, --help     Diese Hilfe
EOF
}

check_path() {
    case $2 in
        /*) ;;
        *) die "$1 muss ein absoluter Pfad sein: $2" ;;
    esac
    case $2 in
        *'
'* | *"$(printf '\r')"*) die "$1 darf keine Zeilenumbrüche enthalten" ;;
    esac
}

# Same quoting as install.sh and platform/xdg_autostart.rs.
quote_exec() {
    escaped=$(printf '%s' "$1" | sed -e 's/\\/\\\\\\\\/g' -e 's/["$`]/\\\\&/g' -e 's/%/%%/g')
    printf '"%s"' "$escaped"
}

prefix=
while [ $# -gt 0 ]; do
    case $1 in
        --prefix)
            [ $# -ge 2 ] || die "--prefix braucht ein Verzeichnis"
            prefix=$2
            shift 2
            ;;
        --prefix=*)
            prefix=${1#--prefix=}
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *) die "unbekannte Option: $1 (siehe --help)" ;;
    esac
done

config_home=
if [ -n "$prefix" ]; then
    check_path "--prefix" "$prefix"
    datadir=$prefix/share
else
    [ -n "${HOME:-}" ] || die "HOME ist nicht gesetzt (oder --prefix angeben)"
    check_path HOME "$HOME"
    prefix=$HOME/.local
    datadir=$prefix/share
    if [ -n "${XDG_DATA_HOME:-}" ]; then
        check_path XDG_DATA_HOME "$XDG_DATA_HOME"
        datadir=$XDG_DATA_HOME
    fi
fi
bindir=$prefix/bin

# The autostart entry lives in the user's config, whatever the prefix is.
if [ -n "${HOME:-}" ]; then
    check_path HOME "$HOME"
    config_home=$HOME/.config
    if [ -n "${XDG_CONFIG_HOME:-}" ]; then
        check_path XDG_CONFIG_HOME "$XDG_CONFIG_HOME"
        config_home=$XDG_CONFIG_HOME
    fi
fi

removed=0
remove_file() {
    if [ -f "$1" ] || [ -L "$1" ]; then
        rm -f -- "$1"
        removed=$((removed + 1))
        printf 'entfernt: %s\n' "$1"
    fi
}

remove_file "$bindir/nexpanel"
remove_file "$datadir/applications/nexpanel.desktop"
for size in 16x16 32x32 48x48 64x64 128x128 256x256; do
    remove_file "$datadir/icons/hicolor/$size/apps/nexpanel.png"
done
remove_file "$datadir/icons/hicolor/scalable/apps/nexpanel.svg"
for doc in README.md THIRD-PARTY-NOTICES.md VERSION.txt; do
    remove_file "$datadir/doc/nexpanel/$doc"
done
rmdir -- "$datadir/doc/nexpanel" 2>/dev/null || true

# Autostart: only an entry whose Exec is exactly this installation (as the app writes it).
if [ -n "$config_home" ]; then
    autostart=$config_home/autostart/nexpanel.desktop
    expected="Exec=$(quote_exec "$bindir/nexpanel") --background"
    if [ -f "$autostart" ] && grep -Fxq -- "$expected" "$autostart"; then
        remove_file "$autostart"
    fi
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -f "$datadir/icons/hicolor/index.theme" ]; then
    gtk-update-icon-cache -q -t "$datadir/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$datadir/applications" ]; then
    update-desktop-database -q "$datadir/applications" >/dev/null 2>&1 || true
fi

if [ "$removed" -eq 0 ]; then
    printf 'Nichts zu entfernen: keine NexPanel-Installation unter %s gefunden.\n' "$prefix"
else
    printf 'NexPanel wurde entfernt (%s Dateien). Einstellungen unter ~/.config/nexpanel bleiben erhalten.\n' "$removed"
fi
