fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/native/macos_bridge.h");
        println!("cargo:rerun-if-changed=src/native/bridge_internal.h");
        println!("cargo:rerun-if-changed=src/native/bridge_capture_ocr.m");
        println!("cargo:rerun-if-changed=src/native/bridge_recording.m");
        println!("cargo:rerun-if-changed=src/native/bridge_panels.m");

        cc::Build::new()
            .file("src/native/bridge_capture_ocr.m")
            .file("src/native/bridge_recording.m")
            .file("src/native/bridge_panels.m")
            .flag("-fobjc-arc")
            .flag("-fmodules")
            .flag("-Wno-deprecated-declarations")
            .compile("nullshot_macos_bridge");

        for fw in [
            "AppKit",
            "Foundation",
            "CoreGraphics",
            "CoreMedia",
            "CoreVideo",
            "AVFoundation",
            "ScreenCaptureKit",
            "Vision",
            "ApplicationServices",
            "QuartzCore",
            "ImageIO",
            "UniformTypeIdentifiers",
            "ServiceManagement",
        ] {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    }
}
