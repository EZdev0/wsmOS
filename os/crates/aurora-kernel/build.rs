fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    // The kernel is a fixed-address Multiboot image, not a position-independent
    // executable. Recent rust-lld defaults to `-pie`; 32-bit absolute bootstrap
    // relocations cannot be resolved in a PIE, so opt out explicitly.
    println!("cargo:rustc-link-arg=-no-pie");
    println!("cargo:rustc-link-arg=-T{}/linker.ld", dir);
    println!("cargo:rerun-if-changed=linker.ld");
}
