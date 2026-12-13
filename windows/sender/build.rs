//! Compile assets/opendisplay.rc (icons, manifest, version info) into both executables.
use std::fs;

fn main() {
    println!("cargo:rerun-if-changed=assets");
    // The version both executables report (`od-sender --version`, the log,
    // the file properties): `$OD_SENDER_VERSION`, which windows-release.yml
    // sets to the release tag (or `<crate version>-dev.<commit>` for a test
    // build), else the crate version, which release-please keeps equal to
    // the release. Like the receiver's OD_RECEIVER_VERSION.
    println!("cargo:rerun-if-env-changed=OD_SENDER_VERSION");
    let ver = std::env::var("OD_SENDER_VERSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=OD_SENDER_VERSION={ver}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The version goes in through a header rather than -D flags: rc.exe,
    // llvm-rc and windres each quote a string macro on the command line differently.
    let out = std::env::var("OUT_DIR").unwrap();
    let mut parts = ver
        .split('.')
        .map(|p| p.split('-').next().unwrap_or("0").to_string());
    let (major, minor, patch) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    fs::write(
        format!("{out}/version.h"),
        format!(
            "#define VER_MAJOR {major}\n#define VER_MINOR {minor}\n#define VER_PATCH {patch}\n#define VER_STRING \"{ver}\"\n"
        ),
    )
    .unwrap();
    // embed-resource adds OUT_DIR to the include path. Without the manifest
    // the tray app cannot start (LoadIconMetric needs Common Controls v6), so
    // a missing resource compiler is an error, not a warning.
    embed_resource::compile(
        "assets/opendisplay.rc",
        embed_resource::ParamsIncludeDirs(["assets"]),
    )
    .manifest_required()
    .unwrap();
}
