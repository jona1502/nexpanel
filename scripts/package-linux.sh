#!/bin/sh
# Builds the Linux release tarball: dist/nexpanel-<version>-linux-x86_64.tar.gz plus .sha256.
#
#   scripts/package-linux.sh [--skip-build] [--binary PATH] [--notices FILE]
#
#   --skip-build     use the existing release binary (target/release/nexpanel)
#   --binary PATH    package this executable instead (the dry run in CI uses a stand-in)
#   --notices FILE   use this THIRD-PARTY-NOTICES.md instead of generating it with pwsh
#
# The tarball unpacks into one folder, nexpanel-<version>-linux-x86_64/, with the binary,
# install.sh, uninstall.sh, share/ (launcher entry and icons), README.md, THIRD-PARTY-NOTICES.md and
# VERSION.txt. The notices and VERSION.txt are also left in dist/linux/ for `cargo deb`.
# The asset names never contain the Windows package name, so the Windows updater ignores them
# (update/release.rs, test linux_assets_never_match_the_windows_package).
set -eu

die() {
    printf 'package-linux.sh: %s\n' "$*" >&2
    exit 1
}

skip_build=0
binary=
notices=
while [ $# -gt 0 ]; do
    case $1 in
        --skip-build)
            skip_build=1
            shift
            ;;
        --binary)
            [ $# -ge 2 ] || die "--binary braucht einen Pfad"
            binary=$2
            shift 2
            ;;
        --notices)
            [ $# -ge 2 ] || die "--notices braucht einen Pfad"
            notices=$2
            shift 2
            ;;
        *) die "unbekannte Option: $1" ;;
    esac
done

[ "$(uname -s)" = Linux ] || die "nur unter Linux (GNU tar, sha256sum) lauffähig"
[ "$(uname -m)" = x86_64 ] || die "nur x86_64 wird paketiert (uname -m: $(uname -m))"

repo=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
manifest=$repo/apps/desktop/Cargo.toml
version=$(awk -F'"' '/^\[/ { in_package = ($0 ~ /^\[package\]/) } in_package && /^version[[:space:]]*=/ { print $2; exit }' "$manifest")
case $version in
    '' | *[!0-9A-Za-z.+-]*) die "Version in $manifest nicht lesbar oder unzulässig: '$version'" ;;
esac

pkg=$repo/apps/desktop/packaging/linux
name=nexpanel-$version-linux-x86_64
dist=$repo/dist
[ -n "$binary" ] || binary=${CARGO_TARGET_DIR:-$repo/target}/release/nexpanel

if [ "$skip_build" -eq 0 ] && [ "$binary" = "${CARGO_TARGET_DIR:-$repo/target}/release/nexpanel" ]; then
    (cd "$repo" && cargo build -p nexpanel --release --locked)
fi
[ -f "$binary" ] || die "Binary fehlt: $binary (ohne --skip-build bauen lassen)"

mkdir -p -- "$dist/linux"
extra=$dist/linux
printf '%s\n' "$version" >"$extra/VERSION.txt"
if [ -n "$notices" ]; then
    [ -f "$notices" ] || die "--notices Datei fehlt: $notices"
    cp -- "$notices" "$extra/THIRD-PARTY-NOTICES.md"
else
    command -v pwsh >/dev/null 2>&1 || die "pwsh fehlt (für THIRD-PARTY-NOTICES.md); installieren oder --notices FILE angeben"
    pwsh -NoProfile -File "$repo/scripts/gen-third-party-notices.ps1" -OutFile "$extra/THIRD-PARTY-NOTICES.md" -Target x86_64-unknown-linux-gnu
fi

stage=$(mktemp -d "$dist/package-XXXXXX")
trap 'rm -rf -- "$stage"' EXIT INT TERM
top=$stage/$name

install -d -m 755 -- "$top"
install -m 755 -- "$binary" "$top/nexpanel"
if command -v strip >/dev/null 2>&1; then
    strip --strip-unneeded -- "$top/nexpanel" 2>/dev/null || true
fi
install -m 755 -- "$pkg/install.sh" "$top/install.sh"
install -m 755 -- "$pkg/uninstall.sh" "$top/uninstall.sh"
install -m 644 -- "$pkg/README.md" "$top/README.md"
install -m 644 -- "$extra/THIRD-PARTY-NOTICES.md" "$top/THIRD-PARTY-NOTICES.md"
install -m 644 -- "$extra/VERSION.txt" "$top/VERSION.txt"
install -D -m 644 -- "$pkg/nexpanel.desktop" "$top/share/applications/nexpanel.desktop"
(cd "$pkg/icons" && find hicolor -type f | LC_ALL=C sort) | while IFS= read -r icon; do
    install -D -m 644 -- "$pkg/icons/$icon" "$top/share/icons/$icon"
done

# Reproducible archive: sorted entries, fixed owner, commit time as modification time.
epoch=${SOURCE_DATE_EPOCH:-}
[ -n "$epoch" ] || epoch=$(git -C "$repo" log -1 --format=%ct 2>/dev/null || true)
[ -n "$epoch" ] || epoch=$(date +%s)
tarball=$name.tar.gz
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" -cf - -C "$stage" "$name" |
    gzip -n -9 >"$dist/$tarball"
(cd "$dist" && sha256sum "$tarball" >"$tarball.sha256")

printf 'Paket: %s\n' "$dist/$tarball"
cat "$dist/$tarball.sha256"
