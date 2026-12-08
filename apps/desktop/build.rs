fn main() {
    slint_build::compile("ui/main.slint").expect("Failed to compile NexPanel UI");
    // Manifest: PerMonitorV2 DPI, Common Controls v6, supportedOS, asInvoker. Linked into the
    // binaries only, so test executables are unaffected.
    embed_windows_manifest();
}

// `cfg(windows)` is the build host here; `embed-resource` is a build-dependency on Windows
// hosts only. A Windows target built from another host gets no embedded manifest.
#[cfg(windows)]
fn embed_windows_manifest() {
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        embed_resource::compile("nexpanel.rc", embed_resource::NONE)
            .manifest_required()
            .expect("Failed to embed NexPanel manifest");
    }
}

#[cfg(not(windows))]
fn embed_windows_manifest() {}
