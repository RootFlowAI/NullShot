fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=src/native/macos_bridge.h");
        println!("cargo:rerun-if-changed=src/native/macos_bridge.m");

        cc::Build::new()
            .file("src/native/macos_bridge.m")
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
