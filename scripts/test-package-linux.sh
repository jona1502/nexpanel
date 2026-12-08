#!/bin/sh
# Checks a Linux tarball from scripts/package-linux.sh in an isolated HOME: checksum, contents,
# install, reinstall, uninstall, and that settings and foreign files survive.
#
#   scripts/test-package-linux.sh [--run-binary] [TARBALL]
#
# TARBALL defaults to the only dist/nexpanel-*-linux-x86_64.tar.gz. --run-binary also starts the
# installed binary with --help (needs the real binary and its shared libraries).
set -eu

fail() {
    printf 'FEHLER: %s\n' "$*" >&2
    exit 1
}

run_binary=0
tarball=
for arg in "$@"; do
    case $arg in
        --run-binary) run_binary=1 ;;
        -*) fail "unbekannte Option: $arg" ;;
        *) tarball=$arg ;;
    esac
done

repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
if [ -z "$tarball" ]; then
    set -- "$repo"/dist/nexpanel-*-linux-x86_64.tar.gz
    [ $# -eq 1 ] && [ -f "$1" ] || fail "genau ein dist/nexpanel-*-linux-x86_64.tar.gz erwartet"
    tarball=$1
fi
tarball=$(CDPATH= cd -- "$(dirname -- "$tarball")" && pwd -P)/$(basename -- "$tarball")

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT INT TERM

has_file() { [ -f "$1" ] || fail "Datei fehlt: $1"; }
has_no_file() { [ ! -e "$1" ] && [ ! -L "$1" ] || fail "Datei sollte fehlen: $1"; }

# 1. Checksum.
(cd "$(dirname -- "$tarball")" && sha256sum -c "$(basename -- "$tarball").sha256" >/dev/null) || fail "Prüfsumme stimmt nicht"

# 2. Archive: one top-level folder, no absolute or parent paths, expected files and modes.
tar -tzf "$tarball" >"$work/list"
if grep -Eq '^/|(^|/)\.\.(/|$)' "$work/list"; then fail "Archiv enthält absolute oder .. Pfade"; fi
top=$(sed -n '1s|/.*||p' "$work/list")
[ -n "$top" ] || fail "Archiv leer"
if grep -Fvq "$top/" "$work/list"; then fail "Archiv hat mehr als einen Ordner oberster Ebene"; fi
case $top in nexpanel-*-linux-x86_64) ;; *) fail "unerwarteter Ordnername: $top" ;; esac
mkdir "$work/extract"
tar -xzf "$tarball" -C "$work/extract"
pkg=$work/extract/$top
for f in nexpanel install.sh uninstall.sh README.md THIRD-PARTY-NOTICES.md VERSION.txt \
    share/applications/nexpanel.desktop share/icons/hicolor/scalable/apps/nexpanel.svg \
    share/icons/hicolor/48x48/apps/nexpanel.png share/icons/hicolor/256x256/apps/nexpanel.png; do
    has_file "$pkg/$f"
done
for f in nexpanel install.sh uninstall.sh; do
    [ -x "$pkg/$f" ] || fail "nicht ausführbar: $f"
done
[ "$top" = "nexpanel-$(cat "$pkg/VERSION.txt")-linux-x86_64" ] || fail "VERSION.txt passt nicht zum Ordnernamen"
if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$pkg/share/applications/nexpanel.desktop" || fail "desktop-file-validate"
fi

# 3. Install into an isolated HOME whose path contains a space.
home="$work/ho me"
mkdir -p "$home/.config/nexpanel" "$home/.config/autostart"
printf '{"x":1}\n' >"$home/.config/nexpanel/settings.json"
printf 'foreign\n' >"$home/.config/autostart/other.desktop"
run() { env -u XDG_DATA_HOME -u XDG_CONFIG_HOME HOME="$home" "$@"; }

run "$pkg/install.sh" >/dev/null
has_file "$home/.local/bin/nexpanel"
has_file "$home/.local/share/applications/nexpanel.desktop"
has_file "$home/.local/share/icons/hicolor/64x64/apps/nexpanel.png"
has_file "$home/.local/share/icons/hicolor/scalable/apps/nexpanel.svg"
has_file "$home/.local/share/doc/nexpanel/THIRD-PARTY-NOTICES.md"
grep -Fxq "Exec=\"$home/.local/bin/nexpanel\"" "$home/.local/share/applications/nexpanel.desktop" || fail "Exec-Zeile falsch"
grep -Fxq 'Icon=nexpanel' "$home/.local/share/applications/nexpanel.desktop" || fail "Icon-Zeile fehlt"
[ -x "$home/.local/bin/nexpanel" ] || fail "installierte Datei nicht ausführbar"
if [ "$run_binary" -eq 1 ]; then
    "$home/.local/bin/nexpanel" --help >/dev/null || fail "nexpanel --help fehlgeschlagen"
fi
run "$pkg/install.sh" >/dev/null || fail "zweite Installation (Ersetzen) fehlgeschlagen"

# 4. Uninstall: package files and the matching autostart entry go, everything else stays.
printf '[Desktop Entry]\nType=Application\nExec="%s/.local/bin/nexpanel" --background\n' "$home" >"$home/.config/autostart/nexpanel.desktop"
run "$pkg/uninstall.sh" >/dev/null
has_no_file "$home/.local/bin/nexpanel"
has_no_file "$home/.local/share/applications/nexpanel.desktop"
has_no_file "$home/.local/share/icons/hicolor/64x64/apps/nexpanel.png"
has_no_file "$home/.local/share/icons/hicolor/scalable/apps/nexpanel.svg"
has_no_file "$home/.local/share/doc/nexpanel/README.md"
has_no_file "$home/.config/autostart/nexpanel.desktop"
has_file "$home/.config/nexpanel/settings.json"
has_file "$home/.config/autostart/other.desktop"
run "$pkg/uninstall.sh" >/dev/null || fail "zweite Deinstallation muss ohne Fehler enden"

# 5. An autostart entry of another installation stays.
printf '[Desktop Entry]\nExec="/opt/else/nexpanel" --background\n' >"$home/.config/autostart/nexpanel.desktop"
run "$pkg/install.sh" >/dev/null
run "$pkg/uninstall.sh" >/dev/null
has_file "$home/.config/autostart/nexpanel.desktop"

# 6. Reserved characters in the prefix end up escaped in the Exec line (and nowhere else evaluated).
prefix="$work/q\"\$z\`y%"
mkdir -p "$prefix"
run "$pkg/install.sh" --prefix "$prefix" >/dev/null
expected_exec='Exec="'$work'/q\\"\\$z\\`y%%/bin/nexpanel"'
grep -Fxq -- "$expected_exec" "$prefix/share/applications/nexpanel.desktop" || {
    grep '^Exec=' "$prefix/share/applications/nexpanel.desktop" >&2
    fail "Escaping der Exec-Zeile falsch (erwartet: $expected_exec)"
}
run "$pkg/uninstall.sh" --prefix "$prefix" >/dev/null
has_no_file "$prefix/bin/nexpanel"

# 7. Refused input.
if run "$pkg/install.sh" --prefix relative/dir >/dev/null 2>&1; then fail "relatives --prefix angenommen"; fi
if run "$pkg/install.sh" --bogus >/dev/null 2>&1; then fail "unbekannte Option angenommen"; fi
if HOME=relative "$pkg/install.sh" >/dev/null 2>&1; then fail "relatives HOME angenommen"; fi

printf 'OK: %s\n' "$(basename -- "$tarball")"
