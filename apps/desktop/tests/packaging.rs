//! Guards the Linux packaging files against typos that only a release build would find: every
//! asset of the `.deb` metadata exists, the launcher entry and the icons belong together, and
//! the shell scripts have Unix line endings.

use std::{fs, path::PathBuf};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(relative: &str) -> String {
    fs::read_to_string(manifest_dir().join(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
}

/// Source paths of the `assets = [...]` array in `[package.metadata.deb]` (first string of each row).
fn deb_asset_sources() -> Vec<String> {
    let manifest = read("Cargo.toml");
    let mut in_assets = false;
    let mut sources = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with("assets = [") {
            in_assets = true;
        } else if in_assets && line == "]" {
            break;
        } else if in_assets && let Some(rest) = line.strip_prefix("[\"") {
            sources.push(rest[..rest.find('"').expect("closing quote")].to_owned());
        }
    }
    sources
}

#[test]
fn deb_assets_exist_except_build_outputs() {
    let sources = deb_asset_sources();
    assert!(sources.len() >= 10, "{sources:?}");
    for source in &sources {
        // The binary comes from the build, the notices from scripts/package-linux.sh.
        if source.starts_with("target/") || source.starts_with("../../dist/") {
            continue;
        }
        assert!(
            manifest_dir().join(source).is_file(),
            "missing asset {source}"
        );
    }
    assert!(sources.iter().any(|s| s == "target/release/nexpanel"));
}

#[test]
fn deb_depends_lists_the_audio_library_and_the_shlibs_marker() {
    let manifest = read("Cargo.toml");
    let depends = manifest
        .lines()
        .find(|l| l.starts_with("depends = "))
        .expect("depends in [package.metadata.deb]");
    assert!(depends.contains("$auto"), "{depends}");
    assert!(depends.contains("libpulse0"), "{depends}");
}

#[test]
fn desktop_entry_and_icons_belong_together() {
    let entry = read("packaging/linux/nexpanel.desktop");
    let value = |key: &str| {
        entry
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap_or_else(|| panic!("{key} missing"))
            .to_owned()
    };
    assert_eq!(
        value("Exec="),
        "nexpanel",
        "install.sh replaces exactly this"
    );
    let icon = value("Icon=");
    assert_eq!(
        icon, "nexpanel",
        "autostart entry and notifications use this name"
    );
    assert_eq!(value("Terminal="), "false");
    assert!(value("Categories=").ends_with(';'));
    for size in [16, 32, 48, 64, 128, 256] {
        let png = manifest_dir().join(format!(
            "packaging/linux/icons/hicolor/{size}x{size}/apps/{icon}.png"
        ));
        let bytes = fs::read(&png).unwrap_or_else(|e| panic!("{}: {e}", png.display()));
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        // IHDR width and height.
        let (w, h) = (
            u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
            u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
        );
        assert_eq!((w, h), (size, size), "{}", png.display());
    }
    assert!(
        read(&format!(
            "packaging/linux/icons/hicolor/scalable/apps/{icon}.svg"
        ))
        .contains("<svg")
    );
}

#[test]
fn shell_scripts_have_unix_line_endings_and_a_shebang() {
    for path in [
        "packaging/linux/install.sh",
        "packaging/linux/uninstall.sh",
        "../../scripts/package-linux.sh",
        "../../scripts/test-package-linux.sh",
    ] {
        let script = read(path);
        assert!(script.starts_with("#!/bin/sh\n"), "{path}");
        assert!(!script.contains('\r'), "{path} has CR characters");
        assert!(script.contains("\nset -eu\n"), "{path}");
    }
}

#[test]
fn tarball_name_is_linux_not_windows() {
    let script = read("../../scripts/package-linux.sh");
    assert!(script.contains("name=nexpanel-$version-linux-x86_64"));
    assert!(!script.contains("windows-x64"));
}
