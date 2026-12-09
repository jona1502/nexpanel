#!/bin/sh
# NexPanel: per-user installation from the release tarball. No root needed.
#
#   ./install.sh [--prefix DIR]
#
# Default prefix is ~/.local: the binary goes to <prefix>/bin, the launcher entry, the icons and
# the documentation to <prefix>/share (or $XDG_DATA_HOME for the default prefix). Existing NexPanel
# files are replaced, settings (~/.config/nexpanel) and autostart are never touched.
set -eu
umask 022

die() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Aufruf: ./install.sh [--prefix VERZEICHNIS]

Installiert NexPanel für den aktuellen Benutzer (kein sudo nötig).
  --prefix DIR   Zielpräfix (absoluter Pfad), Standard: ~/.local
  -h, --help     Diese Hilfe
EOF
}

# Absolute path without line breaks; everything that ends up in a file name or a .desktop file
# goes through this first.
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

# Exec value of a .desktop file for one path: quoted, with the reserved characters escaped on both
# levels of the Desktop Entry specification (same rules as platform/xdg_autostart.rs).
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

src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P) || die "Paketordner nicht gefunden"
for file in nexpanel share/applications/nexpanel.desktop \
    share/icons/hicolor/scalable/apps/nexpanel.svg \
    share/icons/hicolor/48x48/apps/nexpanel.png; do
    [ -f "$src/$file" ] || die "Paketdatei fehlt: $file (Tarball unvollständig entpackt?)"
done

tmp=
cleanup() {
    [ -z "$tmp" ] || rm -f -- "$tmp"
}
trap cleanup EXIT INT TERM

put() { # put MODE SOURCE TARGET
    mkdir -p -- "$(dirname -- "$3")"
    install -m "$1" -- "$2" "$3"
}

put 755 "$src/nexpanel" "$bindir/nexpanel"

# The launcher entry gets the absolute path of the binary just installed.
exec_line="Exec=$(quote_exec "$bindir/nexpanel")"
desktop_target=$datadir/applications/nexpanel.desktop
mkdir -p -- "$datadir/applications"
tmp=$datadir/applications/.nexpanel.desktop.$$
: >"$tmp"
replaced=0
while IFS= read -r line || [ -n "$line" ]; do
    if [ "$line" = "Exec=nexpanel" ]; then
        printf '%s\n' "$exec_line" >>"$tmp"
        replaced=$((replaced + 1))
    else
        printf '%s\n' "$line" >>"$tmp"
    fi
done <"$src/share/applications/nexpanel.desktop"
[ "$replaced" -eq 1 ] || die "nexpanel.desktop im Paket hat nicht genau eine Zeile 'Exec=nexpanel'"
chmod 644 -- "$tmp"
mv -f -- "$tmp" "$desktop_target"
tmp=

for size in 16x16 32x32 48x48 64x64 128x128 256x256; do
    [ -f "$src/share/icons/hicolor/$size/apps/nexpanel.png" ] || continue
    put 644 "$src/share/icons/hicolor/$size/apps/nexpanel.png" "$datadir/icons/hicolor/$size/apps/nexpanel.png"
done
put 644 "$src/share/icons/hicolor/scalable/apps/nexpanel.svg" "$datadir/icons/hicolor/scalable/apps/nexpanel.svg"

for doc in README.md THIRD-PARTY-NOTICES.md VERSION.txt; do
    [ -f "$src/$doc" ] || continue
    put 644 "$src/$doc" "$datadir/doc/nexpanel/$doc"
done

# Icon cache and launcher database are optional; a missing tool or an unwritable theme is no error.
if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -f "$datadir/icons/hicolor/index.theme" ]; then
    gtk-update-icon-cache -q -t "$datadir/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "$datadir/applications" >/dev/null 2>&1 || true
fi

printf 'NexPanel wurde installiert:\n  Programm:  %s/nexpanel\n  Startmenü: %s\n' "$bindir" "$desktop_target"
case ":${PATH:-}:" in
    *":$bindir:"*) ;;
    *) printf 'Hinweis: %s ist nicht im PATH; im Terminal den vollen Pfad angeben oder den Startmenü-Eintrag nutzen.\n' "$bindir" ;;
esac
printf 'Ein laufendes NexPanel erst nach einem Neustart auf die neue Version umstellen (Tray-Menü, Beenden).\n'
printf 'Deinstallation: uninstall.sh aus diesem Paketordner (bei --prefix mit demselben --prefix).\n'
