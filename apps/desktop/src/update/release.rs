//! Reads the GitHub release list and picks the newest release that ships the expected assets.
//! Pure: takes JSON text, performs no network access.

use super::version::Version;
use serde::Deserialize;

pub const REPO: &str = "jona1502/nexpanel";
/// Release list including pre-releases (every 0.x version is a pre-release).
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/jona1502/nexpanel/releases?per_page=30";

/// Largest accepted release-list response.
pub const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;
/// Largest accepted setup, checked against the announced and the received size.
pub const MAX_PACKAGE_BYTES: u64 = 100 * 1024 * 1024;
/// Largest accepted `.sha256` asset.
pub const MAX_HASH_BYTES: u64 = 4 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub prerelease: bool,
    /// The Inno Setup installer and its `.sha256` file.
    pub setup: Asset,
    pub setup_sha256: Asset,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

/// File name of the installer of release `version_text` (the tag without its `v`, see
/// `scripts/installer.iss`). The release also ships a zip; the updater does not use it.
pub fn setup_name(version_text: &str) -> String {
    format!("nexpanel-{version_text}-windows-x64-setup.exe")
}

fn tag_is_plain(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 64
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

/// The download URLs are built here from the tag, never taken from the API response, so a
/// manipulated `browser_download_url` cannot redirect the download.
fn asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{tag}/{name}")
}

/// All usable releases (not draft, parsable tag, setup and its checksum present with their
/// exact names),
/// newest first. Everything else is skipped silently: it may simply be an old release.
pub fn parse_releases(json: &str) -> Result<Vec<Release>, String> {
    let raw: Vec<RawRelease> =
        serde_json::from_str(json).map_err(|e| format!("Release-Liste unlesbar: {e}"))?;
    let mut out = Vec::new();
    for release in raw {
        if release.draft || !tag_is_plain(&release.tag_name) {
            continue;
        }
        let Ok(version) = Version::parse(&release.tag_name) else {
            continue;
        };
        if !release.tag_name.starts_with('v') {
            continue;
        }
        let bare = &release.tag_name[1..];
        let setup_name = setup_name(bare);
        let setup_hash_name = format!("{setup_name}.sha256");
        let find = |name: &str| {
            release
                .assets
                .iter()
                .find(|a| a.name == name)
                .map(|a| Asset {
                    name: name.to_owned(),
                    url: asset_url(&release.tag_name, name),
                    size: a.size,
                })
        };
        if let (Some(setup), Some(setup_sha256)) = (find(&setup_name), find(&setup_hash_name)) {
            out.push(Release {
                version,
                tag: release.tag_name,
                prerelease: release.prerelease,
                setup,
                setup_sha256,
            });
        }
    }
    out.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(out)
}

/// Newest release that is strictly newer than `current`.
pub fn select_update(
    current: &Version,
    releases: &[Release],
    include_prerelease: bool,
) -> Option<Release> {
    releases
        .iter()
        .filter(|r| include_prerelease || !(r.prerelease || r.version.is_prerelease()))
        .filter(|r| r.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version))
        .cloned()
}

/// A well-formed release for tests of other modules.
#[cfg(test)]
pub(crate) fn test_release(tag: &str) -> Release {
    let setup_name = setup_name(&tag[1..]);
    let asset = |name: String| Asset {
        url: asset_url(tag, &name),
        name,
        size: 10,
    };
    Release {
        version: Version::parse(tag).unwrap(),
        tag: tag.into(),
        prerelease: true,
        setup_sha256: asset(format!("{setup_name}.sha256")),
        setup: asset(setup_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tag: &str, draft: bool, pre: bool, assets: &[impl AsRef<str>]) -> String {
        let assets: Vec<String> = assets
            .iter()
            .map(AsRef::as_ref)
            .map(|a| format!(r#"{{"name":"{a}","size":1234,"browser_download_url":"https://evil.example/{a}"}}"#))
            .collect();
        format!(
            r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{pre},"assets":[{}]}}"#,
            assets.join(",")
        )
    }

    fn full(tag: &str, pre: bool) -> String {
        entry(tag, false, pre, &all_assets(&tag[1..]))
    }

    fn zip_name(version: &str) -> String {
        format!("nexpanel-{version}-windows-x64.zip")
    }

    /// Assets of a real release: setup and zip, each with a checksum.
    fn all_assets(version: &str) -> Vec<String> {
        let (zip, setup) = (zip_name(version), setup_name(version));
        vec![
            format!("{zip}.sha256"),
            zip,
            format!("{setup}.sha256"),
            setup,
        ]
    }

    fn list(entries: &[String]) -> String {
        format!("[{}]", entries.join(","))
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn picks_newest_including_prereleases() {
        let json = list(&[
            full("v0.1.0", true),
            full("v0.3.0", true),
            full("v0.2.0", true),
        ]);
        let releases = parse_releases(&json).unwrap();
        assert_eq!(releases[0].tag, "v0.3.0");
        let pick = select_update(&v("0.1.0"), &releases, true).unwrap();
        assert_eq!(pick.version, v("0.3.0"));
        assert!(pick.prerelease);
    }

    #[test]
    fn urls_are_built_from_tag_not_from_api() {
        let json = list(&[full("v0.2.0", true)]);
        let r = &parse_releases(&json).unwrap()[0];
        assert_eq!(
            r.setup.url,
            "https://github.com/jona1502/nexpanel/releases/download/v0.2.0/nexpanel-0.2.0-windows-x64-setup.exe"
        );
        assert_eq!(r.setup_sha256.url, format!("{}.sha256", r.setup.url));
        assert_eq!(
            r.setup_sha256.name,
            "nexpanel-0.2.0-windows-x64-setup.exe.sha256"
        );
        assert_eq!(r.setup.size, 1234);
    }

    #[test]
    fn setup_and_its_checksum_are_required() {
        // 0.2.2 shipped the setup without a checksum: not usable for the updater.
        for missing in [
            setup_name("0.3.0"),
            format!("{}.sha256", setup_name("0.3.0")),
        ] {
            let mut assets = all_assets("0.3.0");
            assets.retain(|a| *a != missing);
            let json = list(&[entry("v0.3.0", false, true, &assets)]);
            assert!(parse_releases(&json).unwrap().is_empty(), "{missing}");
        }
        // The zip is not needed.
        let setup_only = [
            setup_name("0.3.0"),
            format!("{}.sha256", setup_name("0.3.0")),
        ];
        let json = list(&[entry("v0.3.0", false, true, &setup_only)]);
        assert_eq!(parse_releases(&json).unwrap().len(), 1);
        // Setup of another version does not count.
        let json = list(&[entry(
            "v0.3.0",
            false,
            true,
            &[
                &setup_name("0.2.0"),
                &format!("{}.sha256", setup_name("0.3.0")),
            ],
        )]);
        assert!(parse_releases(&json).unwrap().is_empty());
    }

    #[test]
    fn same_or_older_version_is_no_update() {
        let releases =
            parse_releases(&list(&[full("v0.1.0", true), full("v0.0.9", true)])).unwrap();
        assert_eq!(select_update(&v("0.1.0"), &releases, true), None);
        assert_eq!(select_update(&v("0.2.0"), &releases, true), None);
    }

    #[test]
    fn prerelease_is_older_than_its_release() {
        let releases = parse_releases(&list(&[full("v0.2.0-beta.1", true)])).unwrap();
        assert!(select_update(&v("0.2.0"), &releases, true).is_none());
        assert!(select_update(&v("0.1.0"), &releases, true).is_some());
    }

    #[test]
    fn prerelease_filter() {
        let releases =
            parse_releases(&list(&[full("v0.2.0", true), full("v1.0.0-rc.1", false)])).unwrap();
        assert!(select_update(&v("0.1.0"), &releases, false).is_none());
        assert_eq!(
            select_update(&v("0.1.0"), &releases, true).unwrap().tag,
            "v1.0.0-rc.1"
        );
    }

    /// Asset names of the Linux release (`scripts/package-linux.sh`, `cargo deb`) for `version`.
    fn linux_assets(version: &str) -> [String; 4] {
        let tarball = format!("nexpanel-{version}-linux-x86_64.tar.gz");
        [
            format!("{tarball}.sha256"),
            tarball,
            format!("nexpanel_{version}-1_amd64.deb"),
            format!("nexpanel_{version}-1_amd64.deb.sha256"),
        ]
    }

    #[test]
    fn linux_assets_never_match_the_windows_package() {
        for version in ["0.3.0", "1.0.0-rc.1"] {
            let windows = setup_name(version);
            let windows_hash = format!("{windows}.sha256");
            for name in linux_assets(version) {
                assert_ne!(name, windows);
                assert_ne!(name, windows_hash);
                assert!(!name.contains("windows-x64"), "{name}");
            }
        }
    }

    #[test]
    fn a_release_with_only_linux_assets_is_no_update() {
        let assets = linux_assets("0.3.0");
        let refs: Vec<&str> = assets.iter().map(String::as_str).collect();
        let json = list(&[entry("v0.3.0", false, true, &refs)]);
        assert!(parse_releases(&json).unwrap().is_empty());
    }

    #[test]
    fn linux_assets_next_to_the_windows_package_change_nothing() {
        let windows = setup_name("0.3.0");
        let mut names = vec![
            windows.clone(),
            format!("{windows}.sha256"),
            zip_name("0.3.0"),
            format!("{}.sha256", zip_name("0.3.0")),
        ];
        names.extend(linux_assets("0.3.0"));
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let releases = parse_releases(&list(&[entry("v0.3.0", false, true, &refs)])).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].setup.name, windows);
        assert_eq!(releases[0].setup_sha256.name, format!("{windows}.sha256"));
        assert_eq!(
            releases[0].setup.url,
            format!("https://github.com/jona1502/nexpanel/releases/download/v0.3.0/{windows}")
        );
    }

    #[test]
    fn skips_drafts_bad_tags_and_missing_assets() {
        let json = list(&[
            entry("v0.5.0", true, true, &all_assets("0.5.0")),
            full("nightly", true),
            entry("v0.4.0", false, true, &[&setup_name("0.4.0")]),
            entry(
                "v0.3.0",
                false,
                true,
                &["nexpanel-0.3.0-linux.zip", "x.sha256"],
            ),
            entry(
                "v0.2.0",
                false,
                true,
                &[
                    &setup_name("0.9.9"),
                    &format!("{}.sha256", setup_name("0.9.9")),
                ],
            ),
            entry("v../0.1.0", false, true, &[] as &[&str]),
            full("v0.1.5", true),
        ]);
        let releases = parse_releases(&json).unwrap();
        assert_eq!(
            releases.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(),
            ["v0.1.5"]
        );
    }

    #[test]
    fn invalid_json_is_an_error_and_empty_list_is_fine() {
        assert!(parse_releases("<html>").is_err());
        assert!(parse_releases("{}").is_err());
        assert!(parse_releases("[]").unwrap().is_empty());
    }
}
