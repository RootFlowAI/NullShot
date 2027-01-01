use embedinator::{Icon, ResourceBuilder};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Explorer reads the executable's icon before the app creates a window.
    let icon_path = "../../assets/AppIcon-windows.png";
    println!("cargo:rerun-if-changed={icon_path}");
    let png = std::fs::read(icon_path).expect("Failed to read the NullShot icon");
    ResourceBuilder::from_env()
        .add_string("ProductName", "NullShot")
        .add_string("FileDescription", "NullShot")
        .add_icon(1, Icon::from_png_bytes(png))
        .finish();
}
