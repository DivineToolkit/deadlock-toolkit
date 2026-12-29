//! Every dynamic expression of the game: decoded, encoded back, evaluated, its attributes against the material's.
//!
//! cargo test -p s2-material --test expressions -- --ignored --nocapture

use std::collections::{BTreeMap, BTreeSet};

use s2_material::expr::{attribute_hash, evaluate, Expr, Inputs, Op, Slot, Want, FUNCTIONS};
use s2_material::{Kind, Material, Value};
use s2_testkit::{Corpus, Filter, Report};

fn materials() -> Option<Vec<(String, Vec<u8>)>> {
    let corpus = Corpus::open()?;
    let filter = Filter { extensions: vec!["vmat_c".into()], every_nth: 1, max_per_extension: None };
    let mut all = Vec::new();
    corpus.for_each(&filter, |item| all.push((item.path.to_owned(), item.bytes.to_vec())));
    Some(all)
}

#[test]
#[ignore = "reads the installed game"]
fn every_expression_decodes_encodes_and_evaluates() {
    let Some(all) = materials() else { return };
    let parsed: Vec<(&String, &Vec<u8>, Material<'_>)> = all.iter().map(|(p, b)| (p, b, Material::parse(b).unwrap())).collect();
    let (mut codec, mut attrs, mut order, mut synced) = (Report::default(), Report::default(), Report::default(), Report::default());
    let mut ops: BTreeMap<String, usize> = BTreeMap::new();
    let mut funcs: BTreeMap<&str, usize> = BTreeMap::new();
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    let mut baked: BTreeMap<String, usize> = BTreeMap::new();
    let mut samples: Vec<String> = Vec::new();
    let (mut blobs, mut sizes) = (0usize, (usize::MAX, 0usize));
    let (mut hostile, mut panics) = (0usize, 0usize);
    for (path, bytes, m) in &parsed {
        let names = m.render_attributes();
        let mut used: Vec<u32> = Vec::new();
        for kind in [Kind::Dynamic, Kind::DynamicTexture] {
            let want = if kind == Kind::Dynamic { Want::Value } else { Want::Texture };
            for p in m.params(kind) {
                let Value::Expression(b) = p.value else { continue };
                blobs += 1;
                sizes = (sizes.0.min(b.len()), sizes.1.max(b.len()));
                let e = match Expr::decode(b) {
                    Ok(e) => e,
                    Err(err) => {
                        codec.fail("expression", path, &format!("{}: {err}", p.name));
                        continue;
                    }
                };
                if e.encode() == b && matches!(e.ops().last(), Some((at, Op::End)) if at + 1 == b.len()) {
                    codec.pass("expression");
                } else {
                    codec.fail("expression", path, &format!("{}: encode differs or no END at the last byte", p.name));
                }
                for (_, op) in e.ops() {
                    let k = format!("{op:?}");
                    let k = k.split(['(', ' ']).next().unwrap_or_default().to_owned();
                    *ops.entry(k).or_default() += 1;
                    if let Op::Func(n) = op {
                        *funcs.entry(FUNCTIONS[usize::from(*n)].name).or_default() += 1;
                    }
                }
                for h in e.attributes() {
                    if !used.contains(&h) {
                        used.push(h);
                    }
                }
                if samples.len() < 12 && (b.len() > 6 || samples.is_empty()) && !samples.iter().any(|s| s.contains(p.name)) {
                    let text = e.to_text(&names).unwrap_or_else(|| e.listing(&names).replace('\n', "; "));
                    samples.push(format!("{path} {}: {text}", p.name));
                }
                // As the engine at load: no attributes, the material's own params, time 0.
                let bare = evaluate(b, &Inputs::with_material(m), want);
                let key = match &bare {
                    Ok(r) if r.constant => "ok, constant".to_owned(),
                    Ok(_) => "ok, not constant".to_owned(),
                    Err(e) if e.engine_fails() => format!(
                        "engine fails: {}",
                        e.to_string().split(':').next_back().unwrap_or_default().trim().split(' ').take(3).collect::<Vec<_>>().join(" ")
                    ),
                    Err(e) => format!("crate stops: {e}"),
                };
                *outcomes.entry(format!("no attributes: {key}")).or_default() += 1;
                // With every attribute it reads set to 0.5 (textures to a path).
                let mut ctx = Inputs::with_material(m).time(1.0);
                for n in &names {
                    let v = if kind == Kind::DynamicTexture { Slot::Texture("materials/x.vtex".into()) } else { Slot::Value([0.5; 4]) };
                    ctx = ctx.attribute(n, v);
                }
                let full = evaluate(b, &ctx, want);
                let key = match &full {
                    Ok(_) => "ok".to_owned(),
                    Err(e) => format!("{}{e}", if e.engine_fails() { "engine fails: " } else { "crate stops: " }),
                };
                *outcomes.entry(format!("attributes set: {key}")).or_default() += 1;
                // A constant expression against the constant of the same name.
                if let Ok(r) = &bare {
                    if r.constant {
                        let stored = [Kind::Float, Kind::Vector, Kind::Int].iter().find_map(|&k| m.params(k).find(|q| q.name == p.name).map(|q| q.value));
                        let got = match &r.value {
                            Slot::Value(v) => *v,
                            Slot::Texture(_) => [f32::NAN; 4],
                        };
                        let key = match stored {
                            None => "no constant of that name".to_owned(),
                            Some(Value::Float(f)) if f == got[0] => "float equals lane 0".to_owned(),
                            Some(Value::Vector(v)) if v == got => "vector equals".to_owned(),
                            Some(Value::Int(i)) if i as f32 == got[0] => "int equals".to_owned(),
                            Some(other) => format!("differs: {} stored {other:?}, evaluates {got:?} ({path})", p.name),
                        };
                        *baked.entry(key).or_default() += 1;
                    }
                }
                // Hostile variants: truncated, one byte changed, jumps pointed back.
                for cut in 0..b.len() {
                    hostile += 1;
                    panics += usize::from(std::panic::catch_unwind(|| evaluate(&b[..cut], &Inputs::with_material(m), want)).is_err());
                }
                for i in 0..b.len() {
                    for x in [0u8, 1, 2, 3, 4, 5, 0x1d, 0x20, 0x21, 0xff] {
                        let mut v = b.to_vec();
                        v[i] = x;
                        hostile += 1;
                        let ok = std::panic::catch_unwind(|| {
                            let _ = Expr::decode(&v).map(|e| (e.encode(), e.to_text(&[]), e.listing(&[])));
                            evaluate(&v, &ctx, want)
                        });
                        panics += usize::from(ok.is_err());
                    }
                }
            }
        }
        // m_renderAttributesUsed against what the expressions read.
        let listed: BTreeSet<u32> = names.iter().map(|n| attribute_hash(n)).collect();
        let read: BTreeSet<u32> = used.iter().copied().collect();
        if listed == read {
            attrs.pass("material");
        } else {
            attrs.fail("material", path, &format!("listed {names:?}, read {} hashes", read.len()));
        }
        // Keeping the list in step changes nothing in a game file.
        let mut c = m.clone();
        match c.sync_render_attributes(&[]).map(|unnamed| (unnamed, c.to_bytes())) {
            Ok((unnamed, Ok(out))) if unnamed.is_empty() && out == **bytes => synced.pass("material"),
            _ => synced.fail("material", path, "sync_render_attributes changed the file"),
        }
        // The stored order: first use over m_dynamicParams then m_dynamicTextureParams, each expression's own
        // attributes in first-use order, one entry per expression.
        let mut per_expr: Vec<u32> = Vec::new();
        for kind in [Kind::Dynamic, Kind::DynamicTexture] {
            for p in m.params(kind) {
                if let Value::Expression(b) = p.value {
                    per_expr.extend(Expr::decode(b).map(|e| e.attributes()).unwrap_or_default());
                }
            }
        }
        let stored: Vec<u32> = names.iter().map(|n| attribute_hash(n)).collect();
        let mut dedup = per_expr.clone();
        let mut seen = BTreeSet::new();
        dedup.retain(|h| seen.insert(*h));
        if !stored.is_empty() {
            let key = if stored == per_expr {
                "each expression's attributes in turn"
            } else if stored == dedup {
                "first use over all expressions"
            } else if stored.len() == listed.len() {
                "another order, no repeat"
            } else {
                "another order, with repeats"
            };
            order.pass(key);
        }
    }
    println!("{blobs} expressions, {} to {} bytes", sizes.0, sizes.1);
    println!("\n## decode then encode: identical, END at the last byte\n");
    codec.print();
    println!("\nops: {ops:?}\nfunctions: {funcs:?}");
    println!("\n## m_renderAttributesUsed = the set of attributes the expressions read\n");
    attrs.print();
    println!("\n## sync_render_attributes on a game file: identical\n");
    synced.print();
    println!("\n## m_renderAttributesUsed order\n");
    order.print();
    println!("\nevaluation outcomes:");
    for (k, n) in &outcomes {
        println!("  {n:>5} {k}");
    }
    println!("\nconstant expressions against the stored constant: {baked:#?}");
    println!("\nhostile variants run: {hostile}, panics: {panics}");
    println!("\nsamples:");
    for s in &samples {
        println!("  {s}");
    }
    codec.assert_all_pass();
    attrs.assert_all_pass();
    synced.assert_all_pass();
    assert_eq!(blobs, 1_572);
    assert_eq!(panics, 0);
    assert!(outcomes.keys().all(|k| !k.contains("crate stops")), "an expression the engine runs stopped the crate");
}
