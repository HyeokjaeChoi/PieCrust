fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Windows gives the main thread 1 MiB of stack; rune's window startup overflows it in a
    // debug build. macOS and Linux give 8 MiB.
    let target = |key| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo::rustc-link-arg-bins=/STACK:8388608");
    }
}
