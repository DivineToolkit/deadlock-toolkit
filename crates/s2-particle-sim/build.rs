//! Compiles `tests/one_class.rs` only when `S2_SIM_CLASS` names a class file, so that `--all-features` builds without one.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=S2_SIM_CLASS");
    println!("cargo::rustc-check-cfg=cfg(one_class)");
    if std::env::var_os("S2_SIM_CLASS").is_some_and(|v| !v.is_empty()) && std::env::var_os("CARGO_FEATURE_ONE_CLASS").is_some() {
        println!("cargo::rustc-cfg=one_class");
    }
}
