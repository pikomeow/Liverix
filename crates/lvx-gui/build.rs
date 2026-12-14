//! The UI itself is compiled by the `lvx-ui` crate (from `ui/app.slint`).

fn main() {
    // the generated window builds on the main thread's stack: 1 MB (the
    // MSVC default) is too little for it in debug builds
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-examples=/STACK:16777216");
    }
}
