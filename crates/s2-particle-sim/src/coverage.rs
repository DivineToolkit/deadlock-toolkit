//! How much of a set of files the classes and value kinds of this crate cover.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use s2_particle::{Entry, Format, List, ParticleFile, LATEST};

use crate::error::SimError;
use crate::op::ClassDef;
use crate::ops::REGISTRY;
use crate::program::Program;
use crate::report::{FunctionReport, State};
use crate::tables::Tables;
use crate::value::{probe_values, walk_kinds, Kinds};

/// Value kinds beyond stored literals that inputs evaluate as the engine does.
pub const VALUE_KINDS: &[&str] = &[
    "PF_TYPE_RANDOM_UNIFORM",
    "PF_TYPE_RANDOM_BIASED",
    "PF_TYPE_COLLECTION_AGE",
    "PF_TYPE_ENDCAP_AGE",
    "PF_TYPE_CONTROL_POINT_COMPONENT",
    "PF_TYPE_CONTROL_POINT_CHANGE_AGE",
    "PF_TYPE_CONTROL_POINT_SPEED",
    "PF_TYPE_CONTROL_POINT_DISTANCE",
    "PF_TYPE_PARTICLE_NOISE",
    "PF_TYPE_PARTICLE_AGE",
    "PF_TYPE_PARTICLE_AGE_NORMALIZED",
    "PF_TYPE_PARTICLE_FLOAT",
    "PF_TYPE_PARTICLE_INITIAL_FLOAT",
    "PF_TYPE_PARTICLE_VECTOR_COMPONENT",
    "PF_TYPE_PARTICLE_SPEED",
    "PF_TYPE_PARTICLE_NUMBER",
    "PF_TYPE_PARTICLE_NUMBER_NORMALIZED",
    "PF_TYPE_PARTICLE_ROPE_SEGMENT",
    "PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED",
    "PF_MAP_TYPE_MULT",
    "PF_MAP_TYPE_REMAP",
    "PF_MAP_TYPE_REMAP_BIASED",
    "PF_MAP_TYPE_CURVE",
    "PF_MAP_TYPE_NOTCHED",
    "PF_MAP_TYPE_ROUND",
    "PF_MAP_TYPE_MOD",
    "PVEC_TYPE_FLOAT_COMPONENTS",
    "PVEC_TYPE_FLOAT_INTERP_GRADIENT",
    "PVEC_TYPE_FLOAT_INTERP_CLAMPED",
    "PVEC_TYPE_FLOAT_INTERP_OPEN",
    "PVEC_TYPE_CP_VALUE",
    "PVEC_TYPE_CP_RELATIVE_POSITION",
    "PVEC_TYPE_CP_RELATIVE_DIR",
    "PVEC_TYPE_CP_DELTA",
    "PVEC_TYPE_PARTICLE_VECTOR",
    "PVEC_TYPE_PARTICLE_INITIAL_VECTOR",
    "PVEC_TYPE_PARTICLE_VELOCITY",
    "PVEC_TYPE_RANDOM_UNIFORM",
    "PVEC_TYPE_RANDOM_UNIFORM_OFFSET",
    "PT_TYPE_CONTROL_POINT_RANGE",
    "gradient field",
];

/// What one file needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCoverage {
    /// Lower case, `/`, without the `_c` of a compiled file.
    pub name: String,
    pub children: Vec<String>,
    /// The classes its functions are of.
    pub classes: BTreeSet<(List, String)>,
    /// Value kinds beyond stored literals.
    pub kinds: BTreeSet<String>,
    pub functions: Vec<FunctionReport>,
    /// Whether everything runs as in the game, children aside.
    pub exact: bool,
}

impl FileCoverage {
    pub fn read(path: &str, file: &ParticleFile) -> Result<FileCoverage, SimError> {
        let file = latest(file)?;
        let program = Program::build(&file)?;
        let system = file.system();
        let mut kinds = Kinds::new();
        let mut classes = BTreeSet::new();
        for f in List::ALL.into_iter().flat_map(|l| system.functions(l)).filter_map(Entry::function) {
            classes.insert((f.list, f.class().to_owned()));
            if let Ok(o) = f.typed() {
                walk_kinds(o, &mut kinds);
            }
        }
        let children: Vec<String> = system.children().iter().filter_map(|c| c.name()).filter(|n| !n.is_empty()).map(file_name).collect();
        let own = program.report().system.iter().all(|r| matches!(r, crate::Reason::Field { field } if field == "m_Children"));
        let functions = program.report().functions.clone();
        let exact = own && functions.iter().all(|f| f.disabled || f.state == State::Implemented);
        Ok(FileCoverage { name: file_name(path), children, classes, kinds, functions, exact })
    }

    /// Whether every class is in `registry`.
    pub fn has_classes(&self, registry: &[&ClassDef]) -> bool {
        self.classes.iter().all(|(list, class)| registry.iter().any(|d| d.list == *list && d.name == class))
    }

    /// The same, and every value kind is evaluated.
    pub fn is_covered(&self, registry: &[&ClassDef]) -> bool {
        self.has_classes(registry) && self.kinds.iter().all(|k| VALUE_KINDS.contains(&k.as_str()))
    }
}

fn latest(file: &ParticleFile) -> Result<Cow<'_, ParticleFile>, SimError> {
    let mut file = Cow::Borrowed(file);
    if file.format() != Format::Vpcf(LATEST) {
        file.to_mut().upgrade()?;
    }
    Ok(file)
}

/// What came of evaluating the inputs of files without their classes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Probe {
    /// Float, vector and transform inputs seen.
    pub inputs: usize,
    /// Inputs evaluated that use a kind beyond stored literals.
    pub kinds: BTreeMap<String, usize>,
    /// Inputs of a kind this crate does not evaluate.
    pub not_evaluated: BTreeMap<String, usize>,
    /// Inputs evaluated by a rule that is not proven.
    pub unproven: BTreeMap<String, usize>,
    /// Inputs that gave infinity or no number.
    pub not_finite: usize,
}

impl Probe {
    /// Evaluates every input of a file, for the system and for a few made-up particles, at each of these ages.
    pub fn add(&mut self, file: &ParticleFile, tables: &Arc<Tables>, ages: &[f32]) -> Result<(), SimError> {
        probe_values(latest(file)?.as_ref(), tables, ages, self)
    }
}

/// The name files refer to each other by.
pub fn file_name(path: &str) -> String {
    let name = path.to_lowercase().replace('\\', "/");
    name.strip_suffix("_c").map(str::to_owned).unwrap_or(name)
}

/// Covered, out of all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Share {
    pub covered: usize,
    pub all: usize,
}

impl Share {
    fn add(&mut self, covered: bool) {
        self.covered += usize::from(covered);
        self.all += 1;
    }

    pub fn percent(&self) -> f64 {
        if self.all == 0 {
            0.0
        } else {
            self.covered as f64 * 100.0 / self.all as f64
        }
    }
}

/// How many files or effects each measure covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shares {
    /// Every class is implemented.
    pub by_class: Share,
    /// And every value kind.
    pub with_kinds: Share,
    /// And no function is approximate: what the program itself reports.
    pub exact: Share,
}

/// Coverage of a set of files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    pub files: Shares,
    /// An effect is a file no file of the set names as a child, with everything below it.
    pub effects: Shares,
    /// Files that use a class this crate has none of.
    pub missing_classes: BTreeMap<String, usize>,
    /// Files that hold a value kind this crate does not evaluate.
    pub missing_kinds: BTreeMap<String, usize>,
}

/// Measures the files `counted` picks; `files` are all that children may name.
pub fn coverage(files: &[FileCoverage], counted: impl Fn(&FileCoverage) -> bool) -> Coverage {
    let by_name: BTreeMap<&str, &FileCoverage> = files.iter().rev().map(|f| (f.name.as_str(), f)).collect();
    let named: BTreeSet<&str> = files.iter().flat_map(|f| &f.children).map(String::as_str).collect();
    let mut out = Coverage::default();
    let add = |shares: &mut Shares, tree: &[&FileCoverage]| {
        shares.by_class.add(tree.iter().all(|f| f.has_classes(REGISTRY)));
        shares.with_kinds.add(tree.iter().all(|f| f.is_covered(REGISTRY)));
        shares.exact.add(tree.iter().all(|f| f.exact));
    };
    for f in files.iter().filter(|f| counted(f)) {
        add(&mut out.files, &[f]);
        if !named.contains(f.name.as_str()) {
            add(&mut out.effects, &tree(f, &by_name));
        }
        for (list, class) in &f.classes {
            if !REGISTRY.iter().any(|d| d.list == *list && d.name == class) {
                *out.missing_classes.entry(class.clone()).or_default() += 1;
            }
        }
        for k in f.kinds.iter().filter(|k| !VALUE_KINDS.contains(&k.as_str())) {
            *out.missing_kinds.entry(k.clone()).or_default() += 1;
        }
    }
    out
}

fn tree<'a>(root: &'a FileCoverage, by_name: &BTreeMap<&str, &'a FileCoverage>) -> Vec<&'a FileCoverage> {
    let mut seen = BTreeSet::from([root.name.as_str()]);
    let mut out = vec![root];
    let mut next = 0;
    while let Some(f) = out.get(next).copied() {
        next += 1;
        for child in f.children.iter().filter_map(|c| by_name.get(c.as_str())) {
            if seen.insert(child.name.as_str()) {
                out.push(child);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, class: &str, kind: Option<&str>, children: &[&str]) -> FileCoverage {
        FileCoverage {
            name: name.to_owned(),
            children: children.iter().map(|c| (*c).to_owned()).collect(),
            classes: BTreeSet::from([(List::Operators, class.to_owned())]),
            kinds: kind.into_iter().map(str::to_owned).collect(),
            functions: Vec::new(),
            exact: false,
        }
    }

    #[test]
    fn names_agree_with_references() {
        assert_eq!(file_name("Particles\\A\\B.vpcf_c"), "particles/a/b.vpcf");
        assert_eq!(file_name("particles/a.vpcf"), "particles/a.vpcf");
    }

    #[test]
    fn an_effect_counts_with_everything_below_it() {
        let files = [
            file("a", "C_OP_Decay", None, &["b", "gone"]),
            file("b", "C_OP_Decay", None, &["c", "a"]),
            file("c", "C_OP_Nothing", None, &[]),
            file("d", "C_OP_Decay", Some("PF_TYPE_RANDOM_UNIFORM"), &[]),
            file("e", "C_OP_Decay", Some("curve field"), &[]),
            file("r", "C_OP_Decay", None, &["b"]),
        ];
        let c = coverage(&files, |f| f.name != "a");
        assert_eq!(c.files.by_class, Share { covered: 4, all: 5 });
        assert_eq!(c.files.with_kinds, Share { covered: 3, all: 5 });
        // d, e and r: the others are children.
        assert_eq!(c.effects.by_class, Share { covered: 2, all: 3 });
        assert_eq!(c.effects.with_kinds, Share { covered: 1, all: 3 });
        assert_eq!(c.missing_classes, BTreeMap::from([("C_OP_Nothing".to_owned(), 1)]));
        assert_eq!(c.missing_kinds, BTreeMap::from([("curve field".to_owned(), 1)]));
    }
}
