// Modified for creso-kit; see kit/ORIGIN.md.
fn main() {
    // `rust_i18n::i18n!` reads these files without telling Cargo about them.
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=build.rs");
}
