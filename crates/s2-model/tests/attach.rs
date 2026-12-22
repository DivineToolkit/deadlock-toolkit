//! `put_attachment` over every game model: each attachment put back gives the file again, and one hero's
//! attachment put into another hero lands in every mesh with nothing else changed.
//!
//! cargo test -p s2-model --release --test attach -- --ignored --nocapture

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;

use s2_kv3::Path;
use s2_model::{Attachment, Model};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Filter, Item, Report};

#[derive(Default)]
struct Gate {
    back: Report,
    cross: Report,
    n: BTreeMap<String, usize>,
    // The previous hero model's attachments.
    last: Option<(String, Vec<Attachment>)>,
}

// Each attachment of the model put back changes no byte.
fn put_back(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let set = m.attachments().unwrap_or_default();
    if m.mesh_count() == 0 || set.is_empty() {
        return;
    }
    *g.n.entry(format!("meshes agree on their attachments {}", m.attachments_agree().unwrap())).or_default() += 1;
    *g.n.entry("attachments put back".into()).or_default() += set.len();
    let mut e = m.clone();
    for a in &set {
        if let Err(err) = e.put_attachment(a) {
            return g.back.fail("vmdl_c", item.path, &format!("{}: {err}", a.key));
        }
    }
    match e.to_bytes() {
        Ok(b) if b == item.bytes => g.back.pass("vmdl_c"),
        Ok(_) => g.back.fail("vmdl_c", item.path, "the bytes differ"),
        Err(err) => g.back.fail("vmdl_c", item.path, &err.to_string()),
    }
}

// Every MDAT document's tree without `m_attachments` (the string table follows first use when written).
fn without_attachments(bytes: &[u8]) -> Vec<s2_kv3::Node> {
    let res = Resource::parse(bytes).unwrap();
    let mut out = Vec::new();
    for (i, b) in res.blocks().iter().enumerate() {
        if b.kind == FourCC::MDAT {
            let mut d = s2_kv3::decode(res.block(i).unwrap()).unwrap();
            let _ = d.remove_member(&Path::root(), "m_attachments");
            out.push(d.root);
        }
    }
    out
}

fn cross_one(item: &Item<'_>, m: &Model<'_>, a: &Attachment) -> Result<(), String> {
    let before = m.meshes().map(|x| x.attachments()).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let mut e = m.clone();
    e.put_attachment(a).map_err(|e| e.to_string())?;
    let out = e.to_bytes().map_err(|e| e.to_string())?;
    let back = Model::parse(&out).map_err(|e| e.to_string())?;
    for (mesh, old) in back.meshes().zip(&before) {
        let got = mesh.attachments().map_err(|e| e.to_string())?;
        let mine: Vec<&Attachment> = got.iter().filter(|x| x.key.eq_ignore_ascii_case(&a.key)).collect();
        if mine.len() != 1
            || mine[0].key != a.key
            || mine[0].name != a.name
            || mine[0].influences != a.influences
            || mine[0].ignore_rotation != a.ignore_rotation
        {
            return Err(format!("mesh {} does not carry {} as given", mesh.block(), a.key));
        }
        // The other attachments keep their values and order.
        let others = |l: &[Attachment]| l.iter().filter(|x| !x.key.eq_ignore_ascii_case(&a.key)).cloned().collect::<Vec<_>>();
        if others(&got) != others(old) {
            return Err(format!("mesh {}: other attachments changed", mesh.block()));
        }
    }
    // Every other block keeps its bytes, and each MDAT differs only in its attachments.
    let (r0, r1) = (Resource::parse(item.bytes).unwrap(), Resource::parse(&out).unwrap());
    if r0.blocks().len() != r1.blocks().len() {
        return Err("block count changed".into());
    }
    for (i, b) in r0.blocks().iter().enumerate() {
        if b.kind != FourCC::MDAT && r0.block(i) != r1.block(i) {
            return Err(format!("block {i} ({}) changed", b.kind));
        }
    }
    if without_attachments(item.bytes) != without_attachments(&out) {
        return Err("an MDAT changed outside m_attachments".into());
    }
    Ok(())
}

// Attachments of the previous hero whose bones this one has: one it also has (replaced in place) and one it lacks (added).
fn cross(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let set = m.attachments().unwrap_or_default();
    if let Some((from, theirs)) = &g.last {
        let bones: Vec<String> = m.skeleton().unwrap().into_iter().map(|b| b.name).collect();
        let fits = |a: &&Attachment| a.influences.iter().all(|i| i.bone.is_empty() || bones.contains(&i.bone));
        let has = |a: &&Attachment| set.iter().any(|x| x.key.eq_ignore_ascii_case(&a.key));
        let picks = [("replaced", theirs.iter().filter(fits).find(|a| has(a) && !set.contains(a))), ("added", theirs.iter().filter(fits).find(|a| !has(a)))];
        for (how, a) in picks {
            let Some(a) = a else { continue };
            *g.n.entry(format!("hero attachments {how} from another hero")).or_default() += 1;
            match cross_one(item, m, a) {
                Ok(()) => g.cross.pass(how),
                Err(why) => g.cross.fail(how, item.path, &format!("{} from {from}: {why}", a.key)),
            }
        }
    }
    if !set.is_empty() {
        g.last = Some((item.path.to_owned(), set));
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_attachment_puts_back_and_crosses_over() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        let m = Model::parse(item.bytes).unwrap();
        put_back(&mut g, item, &m);
        if item.path.starts_with("models/heroes") && m.mesh_count() > 0 {
            cross(&mut g, item, &m);
        }
    });
    for (k, v) in &g.n {
        println!("{v:>8}  {k}");
    }
    println!("\n## every attachment put back gives the same bytes\n");
    g.back.print();
    println!("\n## another hero's attachment in every mesh, nothing else changed\n");
    g.cross.print();
    g.back.assert_all_pass();
    g.cross.assert_all_pass();
}
