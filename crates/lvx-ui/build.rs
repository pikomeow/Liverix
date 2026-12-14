//! Compiles the Slint UI of the app (`crates/lvx-gui/ui/app.slint`) with the
//! Material style. The .slint files stay next to the GUI code; only the
//! generated Rust (~70 MB) lives here, so editing the GUI logic does not
//! rebuild it.

fn main() {
    // `--features dev-ui`: generate a thin wrapper over the Slint interpreter
    // instead of the whole UI in Rust
    if std::env::var_os("CARGO_FEATURE_DEV_UI").is_some() {
        // SAFETY: the build script is single-threaded at this point
        unsafe { std::env::set_var("SLINT_LIVE_PREVIEW", "1") };
    }
    let config = slint_build::CompilerConfiguration::new().with_style("material".into());
    slint_build::compile_with_config("../lvx-gui/ui/app.slint", config).expect("Slint UI failed to compile");
}
