// The version od-receiver.exe reports (its log and tray tooltip): `$OD_RECEIVER_VERSION`, which
// windows-release.yml sets to the release tag (or `<crate version>-dev.<commit>` for a test
// build), else the crate version, which release-please keeps equal to the release.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=OD_RECEIVER_VERSION");
    let version = std::env::var("OD_RECEIVER_VERSION")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=OD_RECEIVER_VERSION={version}");
}
