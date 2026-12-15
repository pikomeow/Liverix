//! Compiles the Slint UI of the app (`crates/lvx-gui/ui/app.slint`) with the
//! Material style. The .slint files stay next to the GUI code; only the
//! generated Rust lives here, so editing the GUI logic does not rebuild it.
//!
//! Two ways to build the UI:
//! - compiled: ~80 MB of generated Rust, 10+ minutes of rustc; always for
//!   optimised profiles (`release`, `dist-fast`), so what ships never
//!   depends on the source tree;
//! - interpreted: a thin wrapper that loads ui/*.slint at start through the
//!   Slint interpreter and reloads them on save; a rebuild after any change
//!   takes seconds. The default for debug builds (`cargo build`, `cargo run`,
//!   `cargo test`), and with `--features dev-ui` in any profile.
//!
//! `LVX_UI=compiled cargo build` compiles the UI in a debug build as well
//! (to check the generated code or profile it); `LVX_UI=interpreted`
//! interprets it in an optimised build.

fn main() {
    println!("cargo:rerun-if-env-changed=LVX_UI");
    let mode = std::env::var("LVX_UI").unwrap_or_default();
    let debug = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    let interpreted = match mode.as_str() {
        "compiled" => false,
        "interpreted" => true,
        "" => debug || std::env::var_os("CARGO_FEATURE_DEV_UI").is_some(),
        other => panic!("LVX_UI must be `compiled` or `interpreted`, not `{other}`"),
    };
    if interpreted {
        // SAFETY: the build script is single-threaded at this point
        unsafe { std::env::set_var("SLINT_LIVE_PREVIEW", "1") };
    }
    let config = slint_build::CompilerConfiguration::new().with_style("material".into());
    slint_build::compile_with_config("../lvx-gui/ui/app.slint", config).expect("Slint UI failed to compile");
}
