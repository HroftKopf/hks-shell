fn main() {
    println!("cargo:rustc-check-cfg=cfg(hks_liquid_rust_lab)");
    println!("cargo:rustc-cfg=hks_liquid_rust_lab");
}
