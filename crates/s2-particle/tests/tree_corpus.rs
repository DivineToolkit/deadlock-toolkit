//! Tree changes, copies and typed copies over every particle system of the installed game.
//!
//! cargo test -p s2-particle --release --all-features --test tree_corpus -- --ignored --nocapture
#![cfg(feature = "schema")]

use std::collections::BTreeMap;

use s2_kv3::{first_difference, same_values, EncodeOptions, Version};
use s2_particle::typed::{Effective, FloatInput, FloatSource, ObjectRef, Value, ValueError};
use s2_particle::validate::validate;
use s2_particle::{List, ParticleFile};
use s2_testkit::{Corpus, Filter, Report};

fn filter() -> Filter {
    Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None }
}

/// The file as the typed view reads it.
fn open(bytes: &[u8]) -> Result<ParticleFile, String> {
    let mut p = ParticleFile::read(bytes).map_err(|e| e.to_string())?;
    p.upgrade().map_err(|e| e.to_string())?;
    Ok(p)
}

/// Written, read back with the same values, and as free of errors as the game's own files are.
fn check(p: &ParticleFile) -> Result<ParticleFile, String> {
    let back = p.write().and_then(|b| ParticleFile::read(&b)).map_err(|e| format!("write: {e}"))?;
    if let Some(at) = first_difference(&back.document().root, &p.document().root) {
        return Err(format!("read back differently at {at}"));
    }
    match validate(&back, None).errors().next() {
        Some(e) => Err(format!("validate: {e}")),
        None => Ok(back),
    }
}

fn why(e: ValueError) -> String {
    e.to_string()
}

/// Every kind of change to every list, each undone by its opposite.
fn change_all(p: &mut ParticleFile, count: &mut usize) -> Result<(), String> {
    for list in List::ALL {
        let len = p.system().functions(list).len();
        if len == 0 {
            continue;
        }
        let class = |p: &ParticleFile, i: usize| p.system().functions(list)[i].function().map(|f| f.class().to_owned());
        let (first, last) = (class(p, 0), class(p, len - 1));
        p.duplicate_function(list, 0).map_err(why)?;
        p.move_function(list, len, 0).map_err(why)?;
        if class(p, 0) != last || class(p, 1) != first {
            return Err(format!("{list}: a moved function is not where it was put"));
        }
        *count += 1;
        check(p)?;
        p.move_function(list, 0, len).map_err(why)?;
        p.remove_function(list, 1).map_err(why)?;
    }
    let children = p.system().children().len();
    p.add_child(children, "particles/added.vpcf").map_err(why)?.set("m_flDelay", &Value::Float(0.5)).map_err(why)?;
    p.move_child(children, 0).map_err(why)?;
    if p.system().children()[0].name() != Some("particles/added.vpcf") {
        return Err("the added child is not first".into());
    }
    check(p)?;
    p.remove_child(0).map_err(why)?;
    for i in 0..p.system().functions(List::Renderers).len() {
        let mut r = p.function_mut(List::Renderers, i).map_err(why)?;
        let layers = r.as_ref().objects("m_vecTexturesInput").map_or(0, |l| l.len());
        if layers == 0 {
            continue;
        }
        let part = r.as_ref().objects("m_vecTexturesInput").map_err(why)?[0].part();
        r.insert_item("m_vecTexturesInput", layers, &part).map_err(why)?;
        r.move_item("m_vecTexturesInput", layers, 0).map_err(why)?;
        check(p)?;
        p.function_mut(List::Renderers, i).map_err(why)?.remove_item("m_vecTexturesInput", 0).map_err(why)?;
        *count += 1;
    }
    Ok(())
}

/// Each initializer to each place and back, and taken out and put back. Whether the override position is inside the list.
fn every_initializer_away_and_back(start: &ParticleFile) -> Result<bool, String> {
    let list = List::Initializers;
    let functions = start.system().functions(list);
    let of = |p: &ParticleFile| p.system().get("m_nFirstMultipleOverride_BackwardCompat").and_then(|n| n.as_i64());
    let same = |p: &ParticleFile, what: String| match first_difference(&p.document().root, &start.document().root) {
        Some(at) => Err(format!("{what}: differs at {at}")),
        None => Ok(()),
    };
    for (i, f) in functions.iter().enumerate() {
        for to in 0..functions.len() {
            let mut p = start.clone();
            p.move_function(list, i, to).map_err(why)?;
            p.move_function(list, to, i).map_err(why)?;
            same(&p, format!("initializer {i} to {to} and back"))?;
        }
        let Some(f) = f.function() else { continue };
        let mut p = start.clone();
        p.remove_function(list, i).map_err(why)?;
        p.insert_part(list, i, &f.part().map_err(why)?).map_err(why)?;
        same(&p, format!("initializer {i} out and in"))?;
        let copy = p.duplicate_function(list, i).map_err(why)?;
        if of(&p).is_some_and(|l| l >= 0 && ((i as i64) < l) != ((copy as i64) < l)) {
            return Err(format!("the copy of initializer {i} is on the other side"));
        }
        p.remove_function(list, copy).map_err(why)?;
        same(&p, format!("initializer {i} copied"))?;
    }
    Ok(of(start).is_some_and(|l| l > 0 && l < functions.len() as i64))
}

#[test]
#[ignore = "reads the installed game"]
fn every_file_takes_every_change_and_its_undo() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let (mut lists, mut identical, mut old, mut inside) = (0, 0, 0, 0);
    corpus.for_each(&filter(), |item| {
        let changed = open(item.bytes).and_then(|start| {
            let mut p = start.clone();
            change_all(&mut p, &mut lists)?;
            // A child list that was absent stays behind empty.
            if start.system().get("m_Children").is_none() {
                p.definition_mut().and_then(|mut d| d.reset("m_Children")).map_err(why)?;
            }
            if start.system().behavior_version() < 6 {
                old += 1;
                inside += usize::from(every_initializer_away_and_back(&start)?);
            }
            identical += usize::from(p.document() == start.document());
            match first_difference(&p.document().root, &start.document().root) {
                Some(at) => Err(format!("undone, it differs at {at}")),
                None => Ok(()),
            }
        });
        match changed {
            Ok(()) => report.pass("file"),
            Err(e) => report.fail("file", item.path, &e),
        }
    });
    println!("{lists} lists changed; {identical} files stored as before after the undo");
    println!("{old} files below behavior version 6, {inside} with the override position inside the list");
    report.print();
    report.assert_all_pass();
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

#[test]
#[ignore = "reads the installed game"]
fn parts_copy_between_random_files() {
    const PAIRS: usize = 40_000;
    let Some(corpus) = Corpus::open() else { return };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    corpus.for_each(&filter(), |item| files.push((item.path.to_owned(), item.bytes.to_vec())));
    let mut report = Report::default();
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for _ in 0..PAIRS {
        let (a, b) = (random.below(files.len()), random.below(files.len()));
        let ((from_path, from), (to_path, to)) = (&files[a], &files[b]);
        let result = open(from).and_then(|from| {
            let mut to = open(to)?;
            let group = format!("{:?} to {:?}", from.kv3_version(), to.kv3_version());
            let sys = from.system();
            let functions = sys.all_functions();
            // The emitter itself goes in as a child.
            to.add_child(random.below(4), from_path.trim_end_matches("_c")).map_err(why)?;
            if functions.is_empty() {
                check(&to)?;
                return Ok(format!("{group}, a child only"));
            }
            let f = functions[random.below(functions.len())];
            let at = match to.copy_function(&from, f.list, f.index, random.below(8)) {
                Ok(at) => at,
                Err(e @ (ValueError::VersionGate { .. } | ValueError::VersionMeaning { .. } | ValueError::NotGpu(_))) => {
                    *refused.entry(why(e)).or_default() += 1;
                    check(&to)?;
                    return Ok(format!("{group}, refused by rule"));
                }
                Err(e) => return Err(why(e)),
            };
            let back = check(&to)?;
            let copy = back.system().functions(f.list)[at].function().ok_or("no copy")?.part().map_err(why)?;
            match same_values(copy.node(), f.part().map_err(why)?.node()) {
                true => Ok(group),
                false => Err("the copy differs".to_owned()),
            }
        });
        match result {
            Ok(group) => report.pass(&group),
            Err(e) => report.fail("copy", &format!("{from_path} into {to_path}"), &e),
        }
    }
    println!("refused: {refused:#?}");
    report.print();
    report.assert_all_pass();
}

/// Whether each stored field reads the same in the copy, where one at its default may be absent.
fn reads_alike(from: &ObjectRef<'_>, copy: &ObjectRef<'_>, skip: impl Fn(&str) -> bool) -> Result<(), String> {
    for (k, _) in from.stored().filter(|(k, _)| !skip(k) && from.field(k).is_ok()) {
        let Some(v) = from.get(k).map_err(why)? else { continue };
        match copy.effective(k).map_err(why)? {
            Effective::Stored(x) | Effective::Default(x, _) if x == v || format!("{x:?}") == format!("{v:?}") => {}
            x => return Err(format!("{k}: {x:?} is not {v:?}")),
        }
    }
    Ok(())
}

#[test]
#[ignore = "reads the installed game"]
fn every_part_copies_by_its_values() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    corpus.for_each(&filter(), |item| {
        let from = match open(item.bytes) {
            Ok(p) => p,
            Err(e) => return report.fail("read", item.path, &e),
        };
        let sys = from.system();
        let copied = ParticleFile::new().map_err(|e| e.to_string()).and_then(|mut to| {
            let source = sys.typed().map_err(why)?;
            let mut d = to.definition_mut().map_err(why)?;
            // Named values hold free-form data: their objects are copied as parts.
            let named = "m_NamedValueLocals";
            for (i, o) in source.objects(named).map_err(why)?.iter().enumerate() {
                d.insert_item(named, i, &o.part()).map_err(why)?;
            }
            let is_list = |k: &str| List::from_key(k).is_some() || k == named;
            for (k, n) in source.stored().filter(|(k, _)| !is_list(k)) {
                let Ok(f) = source.field(k) else { continue };
                d.set(k, &Value::read(f.field.ty, n).map_err(why)?).map_err(why)?;
            }
            reads_alike(&source, &d.as_ref(), is_list)?;
            report.pass("definition");
            Ok(to)
        });
        let mut to = match copied {
            Ok(to) => to,
            Err(e) => return report.fail("definition", item.path, &e),
        };
        for f in sys.all_functions() {
            let end = to.system().functions(f.list).len();
            let result = f.typed().map_err(why).and_then(|source| {
                let mut copy = to.insert_function(f.list, end, f.class()).map_err(why)?;
                for (k, v) in source.to_value().map_err(why)?.fields() {
                    copy.set(k, v).map_err(why)?;
                }
                reads_alike(&source, &copy.as_ref(), |_| false)
            });
            match result {
                Ok(()) => report.pass(f.list.key()),
                Err(e) => report.fail(f.list.key(), item.path, &e),
            }
        }
        match check(&to) {
            Ok(_) => report.pass("file"),
            Err(e) => report.fail("file", item.path, &e),
        }
    });
    report.print();
    report.assert_all_pass();
}

/// Another value of the same kind, if it is one of numbers.
fn other(v: &Value) -> Option<Value> {
    Some(match v {
        Value::Int(i) => Value::Int(if *i == 3 { 4 } else { 3 }),
        Value::Float(f) => Value::Float(f * 0.5 + 0.3),
        Value::Vector(v) => Value::Vector(v.map(|x| x + 0.1)),
        Value::FloatInput(FloatInput { source: FloatSource::Literal(x), .. }) => Value::FloatInput(FloatInput::literal(x * 2.0 + 1.0)),
        _ => return None,
    })
}

#[test]
#[ignore = "reads the installed game"]
fn a_changed_number_reads_back_in_every_file() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let [mut edits, mut kept] = [0usize; 2];
    corpus.for_each(&filter(), |item| {
        let result = open(item.bytes).and_then(|mut p| {
            let places: Vec<_> = p
                .system()
                .all_functions()
                .iter()
                .filter_map(|f| {
                    let o = f.typed().ok()?;
                    let (k, n, v) = o.stored().find_map(|(k, n)| Some((k, n, other(&o.get(k).ok()??)?)))?;
                    Some((f.list, f.index, k.to_owned(), n.ty, v))
                })
                .collect();
            for (list, index, k, ty, v) in &places {
                let mut f = p.function_mut(*list, *index).map_err(why)?;
                f.set(k, v).map_err(why)?;
                edits += 1;
                kept += usize::from(f.as_ref().field(k).map_err(why)?.node.is_some_and(|n| n.ty == *ty));
            }
            let back = check(&p)?;
            if back.document().root != p.document().root {
                return Err("read back in another form".to_owned());
            }
            for (list, index, k, _, v) in &places {
                let f = back.system().functions(*list)[*index].function().ok_or("gone")?.typed().map_err(why)?;
                if f.get(k).map_err(why)?.as_ref() != Some(v) {
                    return Err(format!("{k} reads back as another value"));
                }
            }
            Ok(())
        });
        match result {
            Ok(()) => report.pass("file"),
            Err(e) => report.fail("file", item.path, &e),
        }
    });
    println!("{edits} values changed, {kept} in the wire type they had");
    report.print();
    report.assert_all_pass();
}

#[test]
#[ignore = "reads the installed game"]
fn every_tree_holds_the_same_values_in_both_versions() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    corpus.for_each(&filter(), |item| {
        let Ok(p) = ParticleFile::read(item.bytes) else { return report.fail("read", item.path, "read") };
        let doc = p.document();
        let (here, there) = if p.kv3_version() == Version::V4 { (Version::V4, Version::V5) } else { (Version::V5, Version::V4) };
        let mut moved = doc.clone();
        moved.root = doc.root.clone().into_version(there);
        let group = format!("{here:?} to {there:?} and back");
        let back = match moved.encode_with(EncodeOptions { version: Some(there), compression: None }).and_then(|b| s2_kv3::decode(&b)) {
            Ok(d) => d.root,
            Err(e) => return report.fail(&group, item.path, &e.to_string()),
        };
        if !same_values(&back, &doc.root) {
            return report.fail(&group, item.path, "other values");
        }
        match same_values(&back.into_version(here), &doc.root) {
            true => report.pass(&group),
            false => report.fail(&group, item.path, "other values on the way back"),
        }
    });
    report.print();
    report.assert_all_pass();
}
