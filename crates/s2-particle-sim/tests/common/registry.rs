use std::fmt::Write;
use std::path::Path;

/// The text of `src/ops/mod.rs` for the class files in `ops`, and how many there are.
pub fn generate(ops: &Path) -> std::io::Result<(String, usize)> {
    let mut text = String::from("// Generated from the class files: cargo run -p s2-particle-sim --example gen-registry\n\nuse crate::op::ClassDef;\n");
    let mut list = String::new();
    let mut classes = 0;
    for role in names(ops, |p| p.is_dir())? {
        let _ = write!(text, "\nmod {role} {{\n");
        for class in names(&ops.join(&role), |p| p.extension().is_some_and(|e| e == "rs"))? {
            let _ = writeln!(text, "    pub mod {class};");
            let _ = writeln!(list, "    &{role}::{class}::CLASS,");
            classes += 1;
        }
        text.push_str("}\n");
    }
    let _ = write!(text, "\n/// Every class this crate runs.\n#[rustfmt::skip]\npub static REGISTRY: &[&ClassDef] = &[\n{list}];\n");
    Ok((text, classes))
}

fn names(dir: &Path, keep: impl Fn(&Path) -> bool) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let path = e?.path();
        if keep(&path) {
            out.extend(path.file_stem().and_then(|s| s.to_str()).map(str::to_owned));
        }
    }
    out.sort();
    Ok(out)
}
