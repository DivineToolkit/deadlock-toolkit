#![cfg(feature = "schema")]

mod common;

use common::*;
use s2_kv3::{same_values, Flag, Node, Typed, Val, Value as Kv, Version, WireType};
use s2_particle::schema::Type;
use s2_particle::typed::{Color, FloatInput, ObjectValue, Part, Value, ValueError};
use s2_particle::validate::{validate, Rule};
use s2_particle::{Format, List, ParticleFile, BEHAVIOR_VERSION};
use s2_resource::{rerl, FourCC};

fn read(root: Node, version: Version) -> ParticleFile {
    ParticleFile::read(&file(root, version, Format::CURRENT)).unwrap_or_else(|e| panic!("{e}"))
}

fn rewritten(p: &ParticleFile) -> ParticleFile {
    let back = p.write().and_then(|b| ParticleFile::read(&b)).unwrap_or_else(|e| panic!("{e}"));
    assert!(same_values(&back.document().root, &p.document().root));
    back
}

fn classes(p: &ParticleFile, list: List) -> Vec<String> {
    p.system().functions(list).into_iter().map(|e| e.function().map_or("null".to_owned(), |f| f.class().to_owned())).collect()
}

const INITS: [&str; 5] = ["C_INIT_RandomColor", "C_INIT_RandomLifeTime", "C_INIT_RandomRadius", "C_INIT_RandomAlpha", "C_INIT_RandomRotation"];

/// Five initializers; those before `limit` skip in old systems when they set nothing new.
fn old_system(behavior: i64, limit: i64) -> ParticleFile {
    read(
        definition(vec![
            ("m_nBehaviorVersion", int(behavior)),
            ("m_nFirstMultipleOverride_BackwardCompat", int(limit)),
            ("m_Initializers", typed_objects(INITS.iter().map(|c| class(c, vec![])).collect())),
        ]),
        Version::V4,
    )
}

fn limit(p: &ParticleFile) -> Option<i64> {
    p.system().get("m_nFirstMultipleOverride_BackwardCompat").and_then(|n| n.as_i64())
}

#[test]
fn a_moved_function_ends_where_it_was_told() {
    let mut p = old_system(12, 3);
    let order = |p: &ParticleFile| classes(p, List::Initializers).iter().map(|c| INITS.iter().position(|i| i == c).unwrap()).collect::<Vec<_>>();
    assert_eq!(p.move_function(List::Initializers, 0, 2), Ok(2));
    assert_eq!(order(&p), [1, 2, 0, 3, 4]);
    assert_eq!(p.move_function(List::Initializers, 4, 0), Ok(0));
    assert_eq!(order(&p), [4, 1, 2, 0, 3]);
    assert_eq!(p.move_function(List::Initializers, 1, 99), Ok(4));
    assert_eq!(order(&p), [4, 2, 0, 3, 1]);
    assert_eq!(p.move_function(List::Initializers, 5, 0), Err(ValueError::NoFunction { list: List::Initializers, index: 5 }));
    assert_eq!(p.move_function(List::Operators, 0, 0), Err(ValueError::NoFunction { list: List::Operators, index: 0 }));
    assert_eq!(p.duplicate_function(List::Initializers, 1), Ok(2));
    assert_eq!(order(&rewritten(&p)), [4, 2, 2, 0, 3, 1]);
    // From behavior version 6 on the engine does not read the position.
    assert_eq!(limit(&p), Some(3));
}

#[test]
fn the_override_position_follows_its_initializers() {
    // Whether each initializer is before the limit must not change when another one comes, goes or moves.
    let before = |p: &ParticleFile| {
        let l = usize::try_from(limit(p).unwrap()).unwrap();
        let mut c: Vec<_> = classes(p, List::Initializers).into_iter().enumerate().map(|(i, c)| (c, i < l)).collect();
        c.sort();
        c
    };
    for l in 0..=5 {
        let start = old_system(5, l);
        let want = before(&start);
        for (i, moved) in INITS.into_iter().enumerate() {
            let mut p = start.clone();
            p.remove_function(List::Initializers, i).unwrap();
            assert_eq!(before(&p), want.iter().filter(|(c, _)| c != moved).cloned().collect::<Vec<_>>(), "limit {l}, removed {i}");
            for to in 0..5 {
                let mut p = start.clone();
                p.move_function(List::Initializers, i, to).unwrap();
                let others = |v: Vec<(String, bool)>| v.into_iter().filter(|(c, _)| c != moved).collect::<Vec<_>>();
                assert_eq!(others(before(&p)), others(want.clone()), "limit {l}, {i} to {to}");
            }
            // Back where it was, everything is as before.
            let mut p = start.clone();
            let at = p.move_function(List::Initializers, i, i).unwrap();
            assert_eq!((at, before(&p)), (i, want.clone()));
        }
        for at in 0..=5 {
            let mut p = start.clone();
            p.insert_function(List::Initializers, at, "C_INIT_InitFloat").unwrap();
            assert_eq!(before(&p).into_iter().filter(|(c, _)| c != "C_INIT_InitFloat").collect::<Vec<_>>(), want, "limit {l}, inserted at {at}");
        }
    }
    let mut p = old_system(5, 2);
    p.insert_function(List::Operators, 0, "C_OP_Decay").unwrap();
    assert_eq!(limit(&p), Some(2));
}

#[test]
fn a_part_from_a_system_that_skips_all_stays_skipped() {
    let list = List::Initializers;
    let limit_after = |from: &ParticleFile| {
        let part = from.system().functions(list)[4].function().unwrap().part().unwrap();
        let mut to = old_system(5, 2);
        to.insert_part(list, 2, &Part::from_bytes(&part.to_bytes().unwrap()).unwrap()).unwrap();
        limit(&to)
    };
    let absent = read(
        definition(vec![("m_nBehaviorVersion", int(5)), ("m_Initializers", typed_objects(INITS.iter().map(|c| class(c, vec![])).collect()))]),
        Version::V4,
    );
    assert_eq!(limit_after(&old_system(5, -1)), Some(3));
    assert_eq!(limit_after(&absent), Some(3));
    assert_eq!(limit_after(&old_system(5, 2)), Some(2));
    assert_eq!(limit_after(&old_system(6, -1)), Some(2));
}

#[test]
fn the_opposite_change_brings_the_override_position_back() {
    let list = List::Initializers;
    let part = |p: &ParticleFile, i: usize| p.system().functions(list)[i].function().unwrap().part().unwrap();
    // A negative position means every initializer and stays; one past the end is before none.
    for l in -1..=7 {
        let start = old_system(5, l);
        let same = |p: &ParticleFile, what: &str| assert!(same_values(&p.document().root, &start.document().root), "limit {l}: {what}");
        for i in 0..5 {
            let mut p = start.clone();
            p.remove_function(list, i).unwrap();
            // Kept outside the file in between.
            let kept = Part::from_bytes(&part(&start, i).to_bytes().unwrap()).unwrap();
            p.insert_part(list, i, &kept).unwrap();
            same(&p, "removed and put back");
            let at = p.duplicate_function(list, i).unwrap();
            let l = limit(&p).unwrap();
            assert!(l < 0 || (i as i64) < l || at as i64 >= l, "a copy is on the side of the first");
            assert!(l < 0 || (i as i64) >= l || (at as i64) < l, "a copy is on the side of the first");
            p.remove_function(list, at).unwrap();
            same(&p, "copied and removed");
            for to in 0..5 {
                p.move_function(list, i, to).unwrap();
                p.move_function(list, to, i).unwrap();
                same(&p, "moved and back");
                // Two moves, undone last first.
                for (a, b) in (0..5).flat_map(|a| (0..5).map(move |b| (a, b))) {
                    let mut p = start.clone();
                    p.move_function(list, i, to).unwrap();
                    p.move_function(list, a, b).unwrap();
                    p.move_function(list, b, a).unwrap();
                    p.move_function(list, to, i).unwrap();
                    same(&p, "two moves and back");
                }
            }
        }
    }
}

#[test]
fn an_initializer_changes_sides_only_when_it_passes_another() {
    let list = List::Initializers;
    // Two before the position, three after; the first goes to each place.
    let limits = (0..5).map(|to| {
        let mut p = old_system(5, 2);
        p.move_function(list, 0, to).unwrap();
        limit(&p).unwrap()
    });
    assert_eq!(limits.collect::<Vec<_>>(), [2, 2, 1, 1, 1]);
    // A position set by hand is what counts from then on.
    let mut p = old_system(5, 1);
    p.move_function(list, 0, 4).unwrap();
    p.definition_mut().unwrap().set("m_nFirstMultipleOverride_BackwardCompat", &Value::Int(2)).unwrap();
    p.move_function(list, 4, 2).unwrap();
    assert_eq!(limit(&p), Some(2));
    // A part made by hand has no side: at the position it goes after it.
    let new = Part::from_node(class("C_INIT_InitFloat", vec![])).unwrap();
    p.insert_part(list, 2, &new).unwrap();
    assert_eq!(limit(&p), Some(2));
}

/// A drawing part as a v5 file stores it: numbers in packed arrays, unsigned constants.
fn sprites() -> Node {
    let scale = |c: f64| obj(vec![("m_nType", s("PVEC_TYPE_LITERAL")), ("m_vLiteralValue", vec3([c, 0.5, 1.0]))]);
    let controls = obj(vec![("m_flFinalTextureScaleU", dbl(2.0)), ("m_bClampUVs", Node::new(WireType::True, Val::None))]);
    let layer = |t: &str| obj(vec![("m_hTexture", res(t)), ("m_TextureControls", controls.clone())]);
    class(
        "C_OP_RenderSprites",
        vec![
            ("m_nOpTimeOffsetSeed", Node::new(WireType::UInt32One, Val::None)),
            ("m_vecColorScale", scale(0.25)),
            ("m_vecTexturesInput", typed_objects(vec![layer("materials/a.vtex"), layer("materials/b.vtex")])),
        ],
    )
}

fn with_sprites() -> ParticleFile {
    read(definition(vec![("m_nBehaviorVersion", int(12)), ("m_Renderers", typed_objects(vec![sprites()]))]), Version::V5)
}

#[test]
fn a_function_moves_between_the_kv3_versions() {
    let from = with_sprites();
    for version in [Version::V4, Version::V5] {
        let mut to = read(sample(), version);
        assert_eq!(to.copy_function(&from, List::Renderers, 0, 9), Ok(1));
        let back = rewritten(&to);
        assert_eq!(back.kv3_version(), version);
        let copy = back.system().functions(List::Renderers)[1].function().unwrap().part().unwrap();
        assert!(same_values(copy.node(), &sprites()));
        let refs: Vec<String> = back.block(FourCC::RERL).map(|b| rerl::read(b).unwrap().into_iter().map(|r| r.name).collect()).unwrap_or_default();
        assert_eq!(refs, ["materials/a.vtex", "materials/b.vtex", "particles/child.vpcf"]);
    }
    let mut to = read(sample(), Version::V5);
    assert_eq!(to.copy_function(&from, List::Renderers, 1, 0), Err(ValueError::NoFunction { list: List::Renderers, index: 1 }));
    // The first operator of the sample is a null.
    let same = to.clone();
    assert_eq!(to.copy_function(&same, List::Operators, 0, 0), Err(ValueError::NoFunction { list: List::Operators, index: 0 }));
    let old = ParticleFile::read(&file(sample(), Version::V4, Format::Vpcf(61))).unwrap();
    assert_eq!(to.copy_function(&old, List::Renderers, 0, 0), Err(ValueError::NotCurrent(Format::Vpcf(61))));
}

#[test]
fn a_part_the_engine_would_drop_or_misread_is_refused() {
    let part = |n: Node| Part::from_node(n).unwrap();
    let mut p = with_sprites();
    let before = p.write().unwrap();
    let list = List::Operators;
    assert!(matches!(p.insert_part(List::Emitters, 0, &part(sprites())), Err(ValueError::WrongList { .. })));
    assert!(matches!(Part::from_node(obj(vec![])), Err(ValueError::UnknownClass(_))));
    assert!(matches!(p.insert_part(List::Initializers, 0, &part(class("C_INIT_CreateSequentialPath", vec![]))), Err(ValueError::VersionGate { .. })));
    let unflagged = class("C_OP_RenderSprites", vec![("m_vecTexturesInput", typed_objects(vec![obj(vec![("m_hTexture", s("a.vtex"))])]))]);
    let Err(ValueError::Refused(problem)) = p.insert_part(List::Renderers, 0, &part(unflagged)) else { panic!() };
    assert_eq!((problem.rule, problem.path.to_string()), (Rule::Unflagged, "m_vecTexturesInput[0].m_hTexture".to_owned()));
    let deep = |n| part(class("C_OP_Decay", vec![("stale", (0..n).fold(int(1), |n, _| arr(vec![n])))]));
    assert_eq!(p.insert_part(list, 0, &deep(62)), Err(ValueError::TooDeep));
    let mut deepest = p.clone();
    deepest.insert_part(list, 0, &deep(61)).unwrap();
    rewritten(&deepest);
    assert!(Part::from_node(int(1)).is_err());
    assert_eq!(p.write().unwrap(), before, "a refused part changes nothing");
    let mut gpu = read(definition(vec![("m_nBehaviorVersion", int(12)), ("m_bIsGPUParticleSystem", Node::new(WireType::True, Val::None))]), Version::V5);
    assert_eq!(gpu.insert_part(List::Renderers, 0, &part(class("C_OP_RenderRopes", vec![]))), Err(ValueError::NotGpu("C_OP_RenderRopes")));
    assert_eq!(gpu.insert_function(List::Renderers, 0, "C_OP_RenderRopes").map(drop), Err(ValueError::NotGpu("C_OP_RenderRopes")));
    // These two lists run on the CPU in such a system too.
    assert_eq!(gpu.insert_part(List::Emitters, 0, &part(class("C_OP_InstantaneousEmitter", vec![]))), Ok(0));
    assert_eq!(gpu.insert_part(List::PreEmission, 0, &part(class("C_OP_SetSingleControlPointPosition", vec![]))), Ok(0));
}

#[test]
fn a_part_no_file_can_hold_is_refused() {
    let ints = |n| Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: vec![Val::Int(1); n] }));
    let stale = [
        Node::new(WireType::Int32, Val::String("x".into())),
        Node { ty: WireType::Int32, flag: Some(Flag::Resource), value: Val::Int(1) },
        ints(0),
        s("a\0b"),
        obj(vec![("a\0b", int(1))]),
    ];
    let start = with_sprites();
    let refused = |r: Result<usize, ValueError>| assert!(matches!(r, Err(ValueError::Unwritable(_))), "{r:?}");
    for version in [Version::V4, Version::V5] {
        let mut start = start.clone();
        if version == Version::V4 {
            start = read(definition(vec![("m_nBehaviorVersion", int(12)), ("m_Renderers", typed_objects(vec![class("C_OP_RenderSprites", vec![])]))]), version);
        }
        for bad in &stale {
            let mut p = start.clone();
            refused(p.insert_part(List::Operators, 0, &Part::from_node(class("C_OP_Decay", vec![("stale", bad.clone())])).unwrap()));
            let layer = Part::of_class("TextureGroup_t", obj(vec![("stale", bad.clone())])).unwrap();
            refused(p.function_mut(List::Renderers, 0).unwrap().insert_item("m_vecTexturesInput", 0, &layer));
            assert_eq!(p.document(), start.document());
        }
        // What does go in can be written.
        let mut p = start.clone();
        if p.insert_part(List::Operators, 0, &Part::from_node(class("C_OP_Decay", vec![("stale", ints(300))])).unwrap()).is_ok() {
            rewritten(&p);
        }
    }
}

#[test]
fn a_part_keeps_outside_a_file() {
    let p = with_sprites();
    let part = p.system().functions(List::Renderers)[0].function().unwrap().part().unwrap();
    assert_eq!(part.class().name, "C_OP_RenderSprites");
    assert_eq!(Part::from_bytes(&part.to_bytes().unwrap()).unwrap(), part);
    // One kept in an older format is converted as a file is.
    let old = class("C_OP_MaxVelocity", vec![("m_flMaxVelocity", dbl(5.0)), ("m_nOverrideCP", int(3))]);
    let bytes = block(obj(vec![("class", s("C_OP_MaxVelocity")), ("part", old.clone())]), Version::V5, Format::Vpcf(61));
    let mut f = ParticleFile::read(&file(definition(vec![("m_Operators", typed_objects(vec![old]))]), Version::V5, Format::Vpcf(61))).unwrap();
    f.upgrade().unwrap();
    let want = f.system().functions(List::Operators)[0].function().unwrap().part().unwrap();
    assert_eq!(Part::from_bytes(&bytes).unwrap().node(), want.node());
    assert!(Part::from_bytes(b"no block").is_err());
    // Its class comes back with it, also where the file does not store one.
    let layer = p.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap().objects("m_vecTexturesInput").unwrap()[0].part();
    let child = read(sample(), Version::V5).system().children()[0].part().unwrap();
    for (part, class) in [(layer, "TextureGroup_t"), (child, "ParticleChildrenInfo_t")] {
        let back = Part::from_bytes(&part.to_bytes().unwrap()).unwrap();
        assert_eq!((back.class().name, &back), (class, &part));
    }
    let kept = |m: Vec<(&str, Node)>| Part::from_bytes(&block(obj(m), Version::V5, Format::CURRENT));
    for bad in [
        vec![("part", obj(vec![]))],
        vec![("class", s("C_OP_Decay"))],
        vec![("class", s("Nothing")), ("part", obj(vec![]))],
        vec![("class", s("C_OP_Decay")), ("part", int(1))],
        vec![("class", s("C_OP_Decay")), ("part", class("C_OP_FadeOut", vec![]))],
    ] {
        assert!(matches!(kept(bad), Err(s2_particle::Error::NotAPart(_))));
    }
    // One kept without a class of its own stores it where the list needs it.
    let bare = kept(vec![("class", s("C_OP_Decay")), ("part", obj(vec![]))]).unwrap();
    let mut to = with_sprites();
    to.insert_part(List::Operators, 0, &bare).unwrap();
    assert_eq!(classes(&rewritten(&to), List::Operators), ["C_OP_Decay"]);
}

#[test]
fn a_part_goes_only_where_its_class_belongs() {
    let mut p = with_sprites();
    p.add_child(0, "particles/a.vpcf").unwrap();
    let child = p.system().children()[0].part().unwrap();
    let layer = p.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap().objects("m_vecTexturesInput").unwrap()[0].part();
    let start = p.clone();
    let wrong = |class, wanted| ValueError::WrongClass { class, wanted };
    let refused = p.function_mut(List::Renderers, 0).unwrap().insert_item("m_vecTexturesInput", 0, &child);
    assert_eq!(refused, Err(wrong("ParticleChildrenInfo_t", "TextureGroup_t")));
    assert_eq!(p.insert_child(0, &layer), Err(wrong("TextureGroup_t", "ParticleChildrenInfo_t")));
    assert!(p.insert_part(List::Operators, 0, &child).is_err());
    assert_eq!(Part::of_class("C_OP_Decay", class("C_OP_FadeOut", vec![])), Err(wrong("C_OP_FadeOut", "C_OP_Decay")));
    assert_eq!(p.document(), start.document());
    let old = ParticleFile::read(&file(sample(), Version::V4, Format::Vpcf(61))).unwrap();
    assert_eq!(old.system().children()[0].part(), Err(ValueError::NotCurrent(Format::Vpcf(61))));
}

#[test]
fn children_come_go_and_move() {
    let mut p = read(sample(), Version::V4);
    let names = |p: &ParticleFile| p.system().children().iter().map(|c| c.name().unwrap_or_default().to_owned()).collect::<Vec<_>>();
    let mut c = p.add_child(9, "particles/b.vpcf").unwrap();
    c.set("m_flDelay", &Value::Float(0.5)).unwrap();
    p.add_child(0, "particles/c.vpcf").unwrap();
    assert_eq!(names(&p), ["particles/c.vpcf", "particles/child.vpcf", "particles/b.vpcf"]);
    assert_eq!(p.move_child(2, 0), Ok(0));
    let back = rewritten(&p);
    assert_eq!(names(&back), ["particles/b.vpcf", "particles/c.vpcf", "particles/child.vpcf"]);
    assert_eq!((back.system().children()[0].delay(), back.system().children()[2].end_cap()), (0.5, true));
    assert!(validate(&back, None).is_clean());
    let part = back.system().children()[2].part().unwrap();
    p.remove_child(1).unwrap();
    assert_eq!(p.insert_child(0, &part), Ok(0));
    p.child_mut(0).unwrap().set("m_ChildRef", &Value::Resource("particles/d.vpcf".into())).unwrap();
    assert_eq!(names(&rewritten(&p)), ["particles/d.vpcf", "particles/b.vpcf", "particles/child.vpcf"]);
    assert!(matches!(p.remove_child(3), Err(ValueError::NoItem { index: 3, .. })));
    assert!(matches!(p.move_child(3, 0), Err(ValueError::NoItem { index: 3, .. })));
    assert!(matches!(p.child_mut(3), Err(ValueError::NoItem { index: 3, .. })));
    for _ in 0..3 {
        p.remove_child(0).unwrap();
    }
    assert!(rewritten(&p).system().children().is_empty());
}

#[test]
fn texture_layers_come_go_and_move() {
    let mut p = with_sprites();
    let mut r = p.function_mut(List::Renderers, 0).unwrap();
    let field = "m_vecTexturesInput";
    r.add_item(field, 1).unwrap().set("m_hTexture", &Value::Resource("materials/new.vtex".into())).unwrap();
    assert_eq!(r.move_item(field, 0, 2), Ok(2));
    let layer = r.as_ref().objects(field).unwrap()[1].part();
    assert_eq!(r.insert_item(field, 9, &layer), Ok(3));
    r.remove_item(field, 0).unwrap();
    assert!(matches!(r.remove_item(field, 3), Err(ValueError::NoItem { index: 3, .. })));
    assert!(matches!(r.add_item("m_flAlphaScale", 0), Err(ValueError::WrongType { .. })));
    assert!(matches!(r.insert_item(field, 0, &Part::from_node(class("C_OP_Decay", vec![])).unwrap()), Err(ValueError::WrongClass { .. })));
    let back = rewritten(&p);
    let r = back.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap();
    let names: Vec<_> = r.objects(field).unwrap().iter().map(|o| o.get("m_hTexture").unwrap()).collect();
    assert_eq!(names, ["b", "a", "b"].map(|n| Some(Value::Resource(format!("materials/{n}.vtex")))));
    let mut d = p.definition_mut().unwrap();
    assert!(matches!(d.add_item("m_Operators", 0), Err(ValueError::FunctionList(List::Operators))));
    assert_eq!(d.set("m_Operators", &Value::List(vec![])), Err(ValueError::FunctionList(List::Operators)));
}

#[test]
fn a_layer_comes_in_the_form_of_the_file_it_goes_into() {
    let from = with_sprites();
    let field = "m_vecTexturesInput";
    let layer = from.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap().objects(field).unwrap()[0].part();
    // Numbers in packed arrays are what only version 5 has.
    let packed = |n| Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: vec![Val::Int(7); n] }));
    let Val::Object(mut m) = layer.node().value.clone() else { panic!() };
    m.push(("stale".to_owned(), packed(3)));
    let layer = Part::of_class("TextureGroup_t", Node::new(WireType::Object, Val::Object(m))).unwrap();
    for version in [Version::V4, Version::V5] {
        let mut to = read(definition(vec![("m_nBehaviorVersion", int(12))]), version);
        to.insert_function(List::Renderers, 0, "C_OP_RenderSprites").unwrap().insert_item(field, 0, &layer).unwrap();
        let back = rewritten(&to);
        let copy = back.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap().objects(field).unwrap()[0].part();
        assert!(same_values(copy.node(), layer.node()));
    }
}

#[test]
fn a_layer_nests_as_deep_as_a_file_can() {
    let deep = |n| Part::of_class("TextureGroup_t", obj(vec![("stale", (0..n).fold(int(1), |n, _| arr(vec![n])))])).unwrap();
    let mut p = with_sprites();
    let insert = |p: &mut ParticleFile, part: &Part| p.function_mut(List::Renderers, 0).unwrap().insert_item("m_vecTexturesInput", 0, part);
    assert_eq!(insert(&mut p.clone(), &deep(60)), Err(ValueError::TooDeep));
    insert(&mut p, &deep(59)).unwrap();
    rewritten(&p);
}

#[test]
fn a_long_list_set_as_a_value_can_be_written() {
    let field = "m_vecTexturesInput";
    let mut p = with_sprites();
    let mut r = p.function_mut(List::Renderers, 0).unwrap();
    let Some(Value::List(two)) = r.as_ref().get(field).unwrap() else { panic!() };
    for n in [255, 256, 300, 3] {
        let list = Value::List(two.iter().cycle().take(n).cloned().collect());
        r.set(field, &list).unwrap();
        assert_eq!(r.as_ref().get(field).unwrap(), Some(list));
    }
    let many = Value::List(two.iter().cycle().take(300).cloned().collect());
    r.set(field, &many).unwrap();
    let back = rewritten(&p);
    assert_eq!(back.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap().get(field).unwrap(), Some(many));
}

#[test]
fn a_function_list_never_goes_as_a_whole() {
    let mut p = with_sprites();
    let start = p.clone();
    for list in List::ALL {
        let (k, refused) = (list.key(), ValueError::FunctionList(list));
        let mut d = p.definition_mut().unwrap();
        assert_eq!(d.reset(k), Err(refused.clone()));
        assert_eq!(d.set(k, &Value::List(vec![])), Err(refused.clone()));
        assert_eq!(d.remove_item(k, 0), Err(refused.clone()));
        assert_eq!(d.move_item(k, 0, 1), Err(refused.clone()));
        assert_eq!(d.add_item(k, 0).map(drop), Err(refused));
        assert!(matches!(d.remove_unknown(k), Err(ValueError::KnownField { .. })));
        assert!(matches!(d.object(k), Err(ValueError::WrongType { .. })));
    }
    assert_eq!(p.document(), start.document());
    assert_eq!(p.definition_mut().unwrap().reset("m_nBehaviorVersion"), Ok(true));
}

#[test]
fn a_function_that_would_mean_something_else_is_refused() {
    let normalized = || obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER_NORMALIZED"))]);
    let yes = || Node::new(WireType::True, Val::None);
    let twist = |cp| class("C_OP_TwistAroundAxis", vec![("m_bLocalSpace", yes()), ("m_nControlPointNumber", int(cp))]);
    let layer = obj(vec![("m_flTextureBlend", normalized())]);
    // The function, and the versions from which on it is read in another way.
    let cases: Vec<(List, Node, &[i64])> = vec![
        (List::Forces, twist(5), &[3]),
        (List::Forces, twist(0), &[]),
        (List::Forces, class("C_OP_TwistAroundAxis", vec![("m_nControlPointNumber", int(5))]), &[]),
        (List::Emitters, class("C_OP_ContinuousEmitter", vec![("m_flEmissionScale", dbl(2.0))]), &[2]),
        (List::Emitters, class("C_OP_NoiseEmitter", vec![("m_flEmissionScale", dbl(0.5))]), &[2]),
        (List::Emitters, class("C_OP_ContinuousEmitter", vec![("m_flEmissionScale", dbl(0.0)), ("m_flEmitRate", dbl(9.0))]), &[]),
        (List::Initializers, class("C_INIT_RemapInitialTransformDirectionToRotation", vec![]), &[4, 7]),
        (List::Initializers, class("C_INIT_CreateFromParentParticles", vec![]), &[9]),
        (List::Initializers, class("C_INIT_InheritFromParentParticles", vec![]), &[9]),
        (List::Renderers, class("C_OP_RenderSprites", vec![("m_nAnimationType", s("ANIMATION_TYPE_FIT_LIFETIME"))]), &[10]),
        (List::Renderers, class("C_OP_RenderSprites", vec![("m_nAnimationType", s("ANIMATION_TYPE_FIXED_RATE"))]), &[]),
        (List::Renderers, class("C_OP_RenderSprites", vec![("m_vecTexturesInput", typed_objects(vec![layer.clone()]))]), &[12]),
        (List::Operators, class("C_OP_SetFloat", vec![("m_InputValue", normalized())]), &[12]),
        (List::Operators, class("C_OP_Decay", vec![("m_bDisableOperator", yes())]), &[5]),
        (List::Operators, class("C_OP_Decay", vec![]), &[]),
    ];
    let items = |f: Vec<Node>| if f.is_empty() { arr(f) } else { typed_objects(f) };
    let system = |v: i64, list: List, f: Vec<Node>| read(definition(vec![("m_nBehaviorVersion", int(v)), (list.key(), items(f))]), Version::V5);
    for (list, node, limits) in cases {
        for (from, to) in (0..=12).flat_map(|a| (0..=12).map(move |b| (a, b))) {
            let mut p = system(to, list, vec![]);
            let start = p.clone();
            let r = p.copy_function(&system(from, list, vec![node.clone()]), list, 0, 0);
            let differs = limits.iter().any(|l| (from < *l) != (to < *l));
            match r {
                Ok(_) => assert!(!differs, "{node:?} {from} to {to}"),
                Err(ValueError::VersionMeaning { from: a, to: b, .. }) => {
                    assert!(differs && (a, b) == (from, to), "{node:?} {from} to {to}");
                    assert_eq!(p.document(), start.document());
                }
                Err(e) => panic!("{node:?} {from} to {to}: {e}"),
            }
        }
    }
    // The items of a list too, and a part kept outside a file; one made by hand is taken as it is.
    let sprites = |layers| class("C_OP_RenderSprites", vec![("m_vecTexturesInput", items(layers))]);
    let old = system(11, List::Renderers, vec![sprites(vec![layer.clone()])]);
    let part = old.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap().objects("m_vecTexturesInput").unwrap()[0].part();
    let part = Part::from_bytes(&part.to_bytes().unwrap()).unwrap();
    let mut p = system(12, List::Renderers, vec![sprites(vec![])]);
    let mut r = p.function_mut(List::Renderers, 0).unwrap();
    assert!(matches!(r.insert_item("m_vecTexturesInput", 0, &part), Err(ValueError::VersionMeaning { from: 11, to: 12, .. })));
    r.insert_item("m_vecTexturesInput", 0, &Part::of_class("TextureGroup_t", layer).unwrap()).unwrap();
}

#[test]
fn a_texture_list_is_one_value() {
    let p = with_sprites();
    let sys = p.system();
    let from = sys.functions(List::Renderers)[0].function().unwrap().typed().unwrap();
    let Some(Value::List(layers)) = from.get("m_vecTexturesInput").unwrap() else { panic!() };
    let Value::Object(first) = &layers[0] else { panic!() };
    assert_eq!((first.class(), first.get("m_hTexture")), ("TextureGroup_t", Some(&Value::Resource("materials/a.vtex".into()))));
    let Some(Value::Object(controls)) = first.get("m_TextureControls") else { panic!() };
    assert_eq!(controls.get("m_flFinalTextureScaleU"), Some(&Value::FloatInput(FloatInput::literal(2.0))));
    for version in [Version::V4, Version::V5] {
        let mut to = read(definition(vec![("m_nBehaviorVersion", int(12))]), version);
        let mut f = to.insert_function(List::Renderers, 0, "C_OP_RenderSprites").unwrap();
        for (k, v) in from.to_value().unwrap().fields() {
            f.set(k, v).unwrap();
        }
        assert_eq!(f.as_ref().to_value(), from.to_value());
        assert!(validate(&rewritten(&to), None).is_clean());
    }
}

#[test]
fn an_object_set_as_a_value_keeps_the_rest_of_its_form() {
    let layer = obj(vec![("stale", int(4)), ("m_hTexture", res("materials/a.vtex")), ("m_flTextureBlend", Node::new(WireType::Float, Val::Float(0.5)))]);
    let ty = Type::Class("TextureGroup_t");
    let r = |n: &Node| match Value::read(ty, n.into()).unwrap() {
        Value::Object(o) => o,
        v => panic!("{v:?}"),
    };
    let mut v = r(&layer);
    v.set("m_flTextureBlend", Value::FloatInput(FloatInput::literal(0.25))).unwrap();
    assert_eq!(v.reset("m_hTexture"), Some(Value::Resource("materials/a.vtex".into())));
    let out = Value::Object(v.clone()).to_node(ty, Some(&layer), Version::V5).unwrap();
    assert_eq!(out, obj(vec![("stale", int(4)), ("m_flTextureBlend", Node::new(WireType::Float, Val::Float(0.25)))]));
    assert_eq!(r(&out), v);
    assert!(matches!(v.set("m_hTexture", Value::Int(1)), Err(ValueError::WrongType { .. })));
    assert!(matches!(v.set("nothing", Value::Int(1)), Err(ValueError::UnknownField { .. })));
    // Another class than the field declares.
    let other = Value::Object(ObjectValue::new("C_OP_Decay").unwrap());
    assert!(matches!(other.to_node(ty, None, Version::V5), Err(ValueError::WrongType { .. })));
    assert!(ObjectValue::new("NoClass").is_err());
    // A pointer names its class only when it is not the declared one; a null one is a value too.
    let ptr = Type::Pointer("CParticleFunctionOperator");
    let decay = Value::Object(ObjectValue::new("C_OP_Decay").unwrap()).to_node(ptr, None, Version::V5).unwrap();
    assert_eq!(decay, class("C_OP_Decay", vec![]));
    assert_eq!(Value::read(ptr, (&Node::new(WireType::Null, Val::None)).into()), Ok(Value::Null));
    let names = Value::List(vec![Value::String("a".into()), Value::String("b".into())]);
    let n = names.to_node(Type::Vec(&Type::String), None, Version::V5).unwrap();
    assert_eq!(n, Node::from_value(&Kv::Array(vec![Kv::String("a".into()), Kv::String("b".into())]), Version::V5).unwrap());
}

#[test]
fn a_changed_number_keeps_its_stored_form() {
    let float = |v| Node::new(WireType::Float, Val::Float(v));
    let node = |v: Value, ty, old: &Node| v.to_node(ty, Some(old), Version::V5).unwrap();
    assert_eq!(node(Value::Float(0.25), Type::Float32, &float(1.5)), float(0.25));
    // 0.1 is not an `f32`: the value goes before the form.
    assert_eq!(node(Value::Float(0.1), Type::Float32, &float(1.5)), dbl(0.1));
    assert_eq!(node(Value::Float(7.0), Type::Float32, &int(5)), int(7));
    assert_eq!(node(Value::Float(7.5), Type::Float32, &int(5)), dbl(7.5));
    assert_eq!(node(Value::Int(9), Type::Int32, &Node::new(WireType::Int64, Val::Int(5))), Node::new(WireType::Int64, Val::Int(9)));
    // An integer the engine would not read as one is not kept.
    assert_eq!(node(Value::Int(9), Type::Int32, &dbl(5.0)), int(9));
    let color = Value::Color(Color::rgb(1, 2, 3)).to_node(Type::Color, Some(&arr(vec![int(9), int(9), int(9)])), Version::V5).unwrap();
    assert_eq!(color, arr(vec![int(1), int(2), int(3)]));
}

#[test]
fn a_new_file_takes_parts_and_children() {
    let mut p = ParticleFile::new().unwrap();
    assert_eq!((p.format(), p.kv3_version(), p.system().behavior_version()), (Format::CURRENT, Version::V5, BEHAVIOR_VERSION));
    assert_eq!(p.block_kinds().collect::<Vec<_>>(), [FourCC::RED2, FourCC::DATA]);
    assert_eq!(validate(&p, None).problems, []);
    let bytes = p.write().unwrap();
    assert_eq!(ParticleFile::read(&bytes).unwrap().write().unwrap(), bytes);
    p.copy_function(&with_sprites(), List::Renderers, 0, 0).unwrap();
    p.insert_function(List::Emitters, 0, "C_OP_InstantaneousEmitter").unwrap();
    p.add_child(0, "particles/child.vpcf").unwrap();
    let back = rewritten(&p);
    assert_eq!(back.block_kinds().collect::<Vec<_>>(), [FourCC::RERL, FourCC::RED2, FourCC::DATA]);
    assert_eq!(validate(&back, None).problems, []);
    let red2 = s2_kv3::decode(back.block(FourCC::RED2).unwrap()).unwrap().to_value();
    let count = |k: &str| red2.get("m_SubassetReferences").and_then(|r| r.get("particle_operator")).and_then(|o| o.get(k)).and_then(Kv::as_i64);
    assert_eq!((count("C_OP_RenderSprites"), count("C_OP_InstantaneousEmitter")), (Some(1), Some(1)));
    assert_eq!(red2.get("m_SearchableUserData").and_then(|u| u.get("particle_maxcount")).and_then(Kv::as_i64), Some(1000));
}
