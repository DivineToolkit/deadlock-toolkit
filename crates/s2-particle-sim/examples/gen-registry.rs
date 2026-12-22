//! Writes `src/ops/mod.rs` from the class files below it.
//! cargo run -p s2-particle-sim --example gen-registry

use std::path::Path;

#[path = "../tests/common/registry.rs"]
mod registry;

fn main() -> std::io::Result<()> {
    let ops = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ops");
    let (text, classes) = registry::generate(&ops)?;
    std::fs::write(ops.join("mod.rs"), text)?;
    println!("{classes} classes");
    Ok(())
}
