// Cargo features are additive. Keep existing --features launcher-only builds
// working even when "full" is enabled by default or via --all-features.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(full_shell)");
    if cfg!(all(feature = "full", not(feature = "launcher-only"))) {
        println!("cargo::rustc-cfg=full_shell");
    }
}
