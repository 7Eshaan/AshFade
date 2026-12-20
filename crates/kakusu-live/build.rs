//! Compile only the local system-framework bridge.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=src/macos.m");
    cc::Build::new()
        .file("src/macos.m")
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .flag("-mmacosx-version-min=12.3")
        .compile("kakusu_capture");
    for framework in [
        "AppKit",
        "CoreGraphics",
        "CoreMedia",
        "CoreVideo",
        "Metal",
        "ScreenCaptureKit",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
