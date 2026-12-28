// Modified for creso-kit; see kit/ORIGIN.md.
#![allow(clippy::disallowed_methods, reason = "build scripts are exempt")]

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(gles)");

    // `gpui_platform_apple` generates its Metal shader header from this
    // crate's sources and reads this directory as `DEP_CRESO_KIT_ENGINE_ROOT`.
    let manifest_dir =
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR");
    println!(
        "cargo::metadata=root={}",
        std::path::Path::new(&manifest_dir).display()
    );

    // Leak detection does bookkeeping on every entity handle, so `test-support`
    // does not enable it: that feature must stay cheap enough to compile into
    // every build. `GPUI_LEAK_DETECTION=1` turns it on.
    println!("cargo::rustc-check-cfg=cfg(gpui_leak_detection)");
    println!("cargo::rerun-if-env-changed=GPUI_LEAK_DETECTION");
    let requested_by_environment =
        std::env::var_os("GPUI_LEAK_DETECTION").is_some_and(|value| !value.is_empty());
    if requested_by_environment {
        println!("cargo::rustc-cfg=gpui_leak_detection");
    }
}
