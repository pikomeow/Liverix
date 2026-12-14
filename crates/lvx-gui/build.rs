//! Compiles the Slint UI with the Material style.

fn main() {
    // `--features dev-ui`: generate a thin wrapper over the Slint interpreter
    // instead of the whole UI in Rust (see Cargo.toml)
    if std::env::var_os("CARGO_FEATURE_DEV_UI").is_some() {
        // SAFETY: the build script is single-threaded at this point
        unsafe { std::env::set_var("SLINT_LIVE_PREVIEW", "1") };
    }
    let config = slint_build::CompilerConfiguration::new().with_style("material".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI failed to compile");
    // the generated window builds on the main thread's stack: 1 MB (the
    // MSVC default) is too little for it in debug builds
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-examples=/STACK:16777216");
    }
}
