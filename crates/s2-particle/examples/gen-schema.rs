//! Writes `src/schema/table.rs` from a schema dump of the game (a directory with `game/citadel/steam.inf` and `DumpSource2/schemas`).
//!
//! cargo run -p s2-particle --example gen-schema -- <schema dump dir> [output file]

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

type Res<T> = Result<T, Box<dyn Error>>;

const MODULES: [&str; 2] = ["particles", "particleslib"];

const LIST_BASES: [(&str, &str); 7] = [
    ("CParticleFunctionPreEmission", "PreEmission"),
    ("CParticleFunctionEmitter", "Emitters"),
    ("CParticleFunctionInitializer", "Initializers"),
    ("CParticleFunctionOperator", "Operators"),
    ("CParticleFunctionForce", "Forces"),
    ("CParticleFunctionConstraint", "Constraints"),
    ("CParticleFunctionRenderer", "Renderers"),
];

#[derive(Default)]
struct Meta {
    min_version: Option<i32>,
    max_version: Option<i32>,
    replacement: Option<String>,
    obsolete: bool,
    gpu: bool,
}

struct Field {
    ty: String,
    name: String,
    default: Option<String>,
    meta: Meta,
}

struct Class {
    parent: Option<String>,
    fields: Vec<Field>,
    meta: Meta,
}

fn main() -> Res<()> {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().ok_or("usage: gen-schema <schema dump dir> [output file]")?);
    let out = args.next().map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("src/schema/table.rs"));
    let build = build_of(&root.join("game/citadel/steam.inf"))?;
    let mut classes = BTreeMap::new();
    let mut enums = BTreeMap::new();
    for module in MODULES {
        let dir = root.join("DumpSource2/schemas").join(module);
        let mut files: Vec<_> = std::fs::read_dir(&dir)?.collect::<Result<_, _>>()?;
        files.sort_by_key(|e| e.file_name());
        for entry in files {
            let text = std::fs::read_to_string(entry.path())?;
            parse(&text, &mut classes, &mut enums).map_err(|e| format!("{}: {e}", entry.path().display()))?;
        }
    }
    // Enums of other modules that particle fields name, such as `ParticleAttachment_t`.
    let named: BTreeSet<String> = classes.values().flat_map(|c| c.fields.iter().map(|f| f.ty.trim().to_owned())).collect();
    let schemas = root.join("DumpSource2/schemas");
    let mut dirs: Vec<_> = std::fs::read_dir(&schemas)?.collect::<Result<_, _>>()?;
    dirs.sort_by_key(|e| e.file_name());
    let missing: Vec<&String> = named.iter().filter(|n| !enums.contains_key(*n) && !classes.contains_key(*n)).collect();
    for name in missing {
        for dir in &dirs {
            let path = dir.path().join(format!("{name}.h"));
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if text.lines().any(|l| l.starts_with("enum ")) {
                parse(&text, &mut BTreeMap::new(), &mut enums).map_err(|e| format!("{}: {e}", path.display()))?;
                break;
            }
        }
    }
    let code = emit(build, &classes, &enums)?;
    std::fs::write(&out, code)?;
    println!("{} classes, {} enums from build {build} written to {}", classes.len(), enums.len(), out.display());
    Ok(())
}

fn build_of(steam_inf: &Path) -> Res<u32> {
    let text = std::fs::read_to_string(steam_inf)?;
    let line = text.lines().find_map(|l| l.trim().strip_prefix("ClientVersion=")).ok_or("no ClientVersion in steam.inf")?;
    Ok(line.trim().parse()?)
}

fn meta_line(line: &str, meta: &mut Meta) -> Res<()> {
    let Some(rest) = line.trim().strip_prefix("// ") else { return Ok(()) };
    let (key, value) = match rest.split_once(" = ") {
        Some((k, v)) => (k, Some(v)),
        None => (rest, None),
    };
    match (key, value) {
        ("MParticleMinVersion", Some(v)) => meta.min_version = Some(v.parse()?),
        ("MParticleMaxVersion", Some(v)) => meta.max_version = Some(v.parse()?),
        ("MParticleReplacementOp", Some(v)) => meta.replacement = Some(v.trim_matches('"').to_owned()),
        ("MObsoleteParticleFunction", _) => meta.obsolete = true,
        ("MGPUParticleFunction", _) => meta.gpu = true,
        _ => {}
    }
    Ok(())
}

fn parse(text: &str, classes: &mut BTreeMap<String, Class>, enums: &mut BTreeMap<String, Vec<(String, i64)>>) -> Res<()> {
    let mut meta = Meta::default();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("//") {
            meta_line(line, &mut meta)?;
            continue;
        }
        if let Some(rest) = line.strip_prefix("enum ") {
            let name = rest.split_whitespace().next().ok_or("enum without a name")?.to_owned();
            let mut values = Vec::new();
            for l in lines.by_ref() {
                if l.starts_with("};") {
                    break;
                }
                let l = l.trim();
                if l.starts_with("//") || l == "{" || l.is_empty() {
                    continue;
                }
                let (n, v) = l.trim_end_matches(',').split_once(" = ").ok_or_else(|| format!("enum value line {l:?}"))?;
                values.push((n.to_owned(), v.parse()?));
            }
            enums.insert(name, values);
            return Ok(());
        }
        let head = line.strip_prefix("class ").or_else(|| line.strip_prefix("struct "));
        if let Some(rest) = head {
            let (name, parent) = match rest.split_once(" : public ") {
                Some((n, p)) => (n.trim(), Some(p.trim().to_owned())),
                None => (rest.trim(), None),
            };
            if parent.as_deref().is_some_and(|p| p.contains(',')) {
                return Err(format!("{name} has more than one base").into());
            }
            let class_meta = std::mem::take(&mut meta);
            let mut fields = Vec::new();
            for l in lines.by_ref() {
                if l.starts_with("};") {
                    break;
                }
                let t = l.trim();
                if t.starts_with("//") {
                    meta_line(t, &mut meta)?;
                    continue;
                }
                if t == "{" || t.is_empty() {
                    continue;
                }
                let (decl, default) = match t.split_once("; // = ") {
                    Some((d, v)) => (d, Some(v.to_owned())),
                    None => (t.strip_suffix(';').ok_or_else(|| format!("field line {t:?}"))?, None),
                };
                let (ty, fname) = decl.rsplit_once(' ').ok_or_else(|| format!("field line {t:?}"))?;
                fields.push(Field { ty: ty.to_owned(), name: fname.to_owned(), default, meta: std::mem::take(&mut meta) });
            }
            classes.insert(name.to_owned(), Class { parent, fields, meta: class_meta });
            return Ok(());
        }
    }
    Ok(())
}

fn chain<'a>(classes: &'a BTreeMap<String, Class>, name: &'a str) -> Vec<&'a str> {
    let mut out = vec![name];
    let mut next = classes.get(name).and_then(|c| c.parent.as_deref());
    while let Some(p) = next {
        if out.contains(&p) || out.len() > 64 {
            break;
        }
        out.push(p);
        next = classes.get(p).and_then(|c| c.parent.as_deref());
    }
    out
}

fn inner(ty: &str, prefix: &str) -> Option<String> {
    let rest = ty.strip_prefix(prefix)?.strip_suffix('>')?;
    Some(rest.trim().to_owned())
}

fn ty_expr(ty: &str, classes: &BTreeMap<String, Class>, enums: &BTreeMap<String, Vec<(String, i64)>>) -> Res<String> {
    let ty = ty.trim();
    let simple = match ty {
        "bool" => Some("Type::Bool"),
        // Not a schema type; the game stores it as an int.
        "int32" | "ParticleParamID_t" => Some("Type::Int32"),
        "uint32" => Some("Type::UInt32"),
        "uint16" => Some("Type::UInt16"),
        "float32" => Some("Type::Float32"),
        "bitfield:1" => Some("Type::Bitfield"),
        "ParticleAttributeIndex_t" => Some("Type::AttributeIndex"),
        "Vector" => Some("Type::Vector"),
        "QAngle" => Some("Type::QAngle"),
        "Color" => Some("Type::Color"),
        "CUtlString" | "CUtlSymbolLarge" | "CGlobalSymbol" => Some("Type::String"),
        "CParticleNamedValueRef" => Some("Type::NamedValueRef"),
        "CPiecewiseCurve" => Some("Type::Curve"),
        "CColorGradient" => Some("Type::Gradient"),
        _ => None,
    };
    if let Some(s) = simple {
        return Ok(s.to_owned());
    }
    if let Some(n) = ty.strip_prefix("char[").and_then(|r| r.strip_suffix(']')) {
        return Ok(format!("Type::FixedString({})", n.parse::<u16>()?));
    }
    if let Some(info) = inner(ty, "CStrongHandle<") {
        return Ok(format!("Type::Resource({info:?})"));
    }
    if let Some(item) = inner(ty, "CUtlVector<").or_else(|| inner(ty, "CUtlLeanVector<")) {
        return Ok(format!("Type::Vec(&{})", ty_expr(&item, classes, enums)?));
    }
    if let Some(target) = ty.strip_suffix('*') {
        let target = target.trim();
        if classes.contains_key(target) {
            return Ok(format!("Type::Pointer({target:?})"));
        }
        return Ok(format!("Type::Other({ty:?})"));
    }
    if enums.contains_key(ty) {
        return Ok(format!("Type::Enum({ty:?})"));
    }
    if classes.contains_key(ty) {
        let bases = chain(classes, ty);
        return Ok(if bases.contains(&"CParticleFloatInput") {
            format!("Type::FloatInput({ty:?})")
        } else if bases.contains(&"CParticleVecInput") {
            format!("Type::VecInput({ty:?})")
        } else if ty == "CParticleTransformInput" {
            "Type::TransformInput".to_owned()
        } else if ty == "CParticleModelInput" {
            "Type::ModelInput".to_owned()
        } else {
            format!("Type::Class({ty:?})")
        });
    }
    Ok(format!("Type::Other({ty:?})"))
}

/// The dump's default text as a `DefaultValue` expression; a small reader for its JSON-like form.
fn default_expr(text: &str) -> Res<String> {
    let mut p = Reader { s: text.as_bytes(), at: 0 };
    let e = p.value()?;
    p.ws();
    if p.at != p.s.len() {
        return Err(format!("trailing text in default {text:?}").into());
    }
    Ok(e)
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn ws(&mut self) {
        while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.at) == Some(&c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Res<String> {
        if !self.eat(b'"') {
            return Err("expected a string".into());
        }
        let start = self.at;
        while self.s.get(self.at).is_some_and(|&c| c != b'"') {
            self.at += 1;
        }
        let s = std::str::from_utf8(self.s.get(start..self.at).ok_or("unterminated string")?)?.to_owned();
        self.at += 1;
        Ok(s)
    }

    fn number(&mut self) -> Res<f64> {
        self.ws();
        let start = self.at;
        while self.s.get(self.at).is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c)) {
            self.at += 1;
        }
        Ok(std::str::from_utf8(self.s.get(start..self.at).ok_or("bad number")?)?.parse()?)
    }

    fn value(&mut self) -> Res<String> {
        self.ws();
        match self.s.get(self.at) {
            Some(b'"') => Ok(format!("DefaultValue::Str({:?})", self.string()?)),
            Some(b'[') => {
                self.at += 1;
                let mut nums = Vec::new();
                while !self.eat(b']') {
                    nums.push(lit(self.number()?));
                    self.eat(b',');
                }
                Ok(format!("DefaultValue::Numbers(&[{}])", nums.join(", ")))
            }
            Some(b'{') => {
                self.at += 1;
                let mut members = Vec::new();
                while !self.eat(b'}') {
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return Err("expected ':'".into());
                    }
                    members.push(format!("({k:?}, {})", self.value()?));
                    self.eat(b',');
                }
                Ok(format!("DefaultValue::Members(&[{}])", members.join(", ")))
            }
            _ if self.s[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok("DefaultValue::Bool(true)".to_owned())
            }
            _ if self.s[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok("DefaultValue::Bool(false)".to_owned())
            }
            _ => Ok(format!("DefaultValue::Number({})", lit(self.number()?))),
        }
    }
}

fn lit(v: f64) -> String {
    let s = format!("{v:?}");
    if s.contains(['.', 'e', 'i', 'N']) {
        s
    } else {
        format!("{s}.0")
    }
}

fn opt<T: std::fmt::Display>(v: &Option<T>) -> String {
    v.as_ref().map_or("None".to_owned(), |v| format!("Some({v})"))
}

fn emit(build: u32, classes: &BTreeMap<String, Class>, enums: &BTreeMap<String, Vec<(String, i64)>>) -> Res<String> {
    let bases: BTreeSet<&str> = classes.values().filter_map(|c| c.parent.as_deref()).collect();
    let mut out = String::new();
    writeln!(out, "// Generated by `cargo run -p s2-particle --example gen-schema`; do not edit. Build {build}.")?;
    writeln!(out)?;
    writeln!(out, "use super::{{Class, DefaultValue, Enum, Field, Schema, Type}};")?;
    writeln!(out, "use crate::List;")?;
    writeln!(out)?;
    writeln!(out, "pub(super) static SCHEMA: Schema = Schema {{ build: {build}, classes: CLASSES, enums: ENUMS }};")?;
    writeln!(out)?;
    writeln!(out, "static CLASSES: &[Class] = &[")?;
    for (name, c) in classes {
        let list = chain(classes, name).iter().find_map(|b| LIST_BASES.iter().find(|(base, _)| base == b).map(|(_, l)| format!("List::{l}")));
        let has_enum = c.fields.iter().any(|f| enums.contains_key(f.ty.trim()));
        let any_default = c.fields.iter().any(|f| f.default.is_some());
        // The dumper prints every enum of an instance it made, and nothing for bases it could not make.
        let dump_defaults = any_default || (!has_enum && !bases.contains(name.as_str()));
        writeln!(
            out,
            "    Class {{ name: {name:?}, parent: {}, list: {}, min_version: {}, max_version: {}, replacement: {}, obsolete: {}, gpu: {}, dump_defaults: {dump_defaults}, fields: &[",
            opt(&c.parent.as_ref().map(|p| format!("{p:?}"))),
            opt(&list),
            opt(&c.meta.min_version),
            opt(&c.meta.max_version),
            opt(&c.meta.replacement.as_ref().map(|r| format!("{r:?}"))),
            c.meta.obsolete,
            c.meta.gpu,
        )?;
        for f in &c.fields {
            let default = f.default.as_deref().map(default_expr).transpose().map_err(|e| format!("{name}.{}: {e}", f.name))?;
            writeln!(
                out,
                "        Field {{ name: {:?}, ty: {}, default: {}, min_version: {}, max_version: {} }},",
                f.name,
                ty_expr(&f.ty, classes, enums)?,
                opt(&default),
                opt(&f.meta.min_version),
                opt(&f.meta.max_version),
            )?;
        }
        writeln!(out, "    ] }},")?;
    }
    writeln!(out, "];")?;
    writeln!(out)?;
    writeln!(out, "static ENUMS: &[Enum] = &[")?;
    for (name, values) in enums {
        let vals: Vec<String> = values.iter().map(|(n, v)| format!("({n:?}, {v})")).collect();
        writeln!(out, "    Enum {{ name: {name:?}, values: &[{}] }},", vals.join(", "))?;
    }
    writeln!(out, "];")?;
    Ok(out)
}
