#![cfg(feature = "schema")]

mod common;

use std::collections::BTreeMap;

use common::*;
use s2_kv3::{Node, Path, Val, Version, WireType};
use s2_particle::typed::{Color, ColorValue, ValueError};
use s2_particle::{Format, ParticleFile};
use s2_testkit::{Corpus, Filter};

fn layer() -> Node {
    obj(vec![("m_Stops", arr(vec![obj(vec![("m_flPosition", dbl(0.0)), ("m_Color", arr(vec![int(7), int(8), int(9)]))])]))])
}

fn colourful() -> ParticleFile {
    let stops = arr(vec![
        obj(vec![("m_flPosition", dbl(0.0)), ("m_Color", arr(vec![int(255), int(0), int(0)]))]),
        obj(vec![("m_flPosition", dbl(1.0)), ("m_Color", arr(vec![int(0), int(0), int(255), int(128)]))]),
    ]);
    let gradient = obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_INTERP_GRADIENT")), ("m_Gradient", obj(vec![("m_Stops", stops)]))]);
    let root = definition(vec![
        ("m_nBehaviorVersion", int(12)),
        ("m_ConstantColor", arr(vec![int(1), int(2), int(3), int(4)])),
        (
            "m_Initializers",
            typed_objects(vec![
                class("C_INIT_RandomColor", vec![("m_ColorMin", arr(vec![int(10), int(20), int(30)]))]),
                class("C_INIT_InitVec", vec![("m_InputValue", obj(vec![("m_nType", s("PVEC_TYPE_LITERAL")), ("m_vLiteralValue", vec3([1.0, 0.5, 0.0]))]))]),
            ]),
        ),
        (
            "m_Operators",
            typed_objects(vec![
                class("C_OP_SetVec", vec![("m_InputValue", gradient)]),
                // Radius, not a colour.
                class("C_OP_SetVec", vec![("m_InputValue", vec3([1.0, 1.0, 1.0])), ("m_nOutputField", int(3))]),
            ]),
        ),
        (
            "m_Renderers",
            typed_objects(vec![class(
                "C_OP_RenderSprites",
                vec![
                    ("m_vecColorScale", vec3([0.5, 0.5, 0.5])),
                    // A texture layer's gradient is drawn only when it replaces the texture.
                    (
                        "m_vecTexturesInput",
                        typed_objects(vec![
                            obj(vec![("m_Gradient", layer())]),
                            obj(vec![("m_bReplaceTextureWithGradient", Node::new(WireType::True, Val::None)), ("m_Gradient", layer())]),
                        ]),
                    ),
                ],
            )]),
        ),
    ]);
    ParticleFile::read(&file(root, Version::V5, Format::CURRENT)).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn colours_are_found_by_type_and_by_the_attribute_written() {
    let p = colourful();
    let sites: Vec<(String, ColorValue)> = p.system().colors().unwrap().into_iter().map(|s| (s.path.to_string(), s.value)).collect();
    assert_eq!(
        sites,
        [
            ("m_ConstantColor".to_owned(), ColorValue::Bytes(Color::rgba(1, 2, 3, 4))),
            ("m_Initializers[0].m_ColorMin".to_owned(), ColorValue::Bytes(Color::rgb(10, 20, 30))),
            ("m_Initializers[1].m_InputValue.m_vLiteralValue".to_owned(), ColorValue::Unit([1.0, 0.5, 0.0])),
            ("m_Operators[0].m_InputValue.m_Gradient.m_Stops[0].m_Color".to_owned(), ColorValue::Bytes(Color::rgb(255, 0, 0))),
            ("m_Operators[0].m_InputValue.m_Gradient.m_Stops[1].m_Color".to_owned(), ColorValue::Bytes(Color::rgba(0, 0, 255, 128))),
            ("m_Renderers[0].m_vecColorScale".to_owned(), ColorValue::Unit([0.5, 0.5, 0.5])),
            ("m_Renderers[0].m_vecTexturesInput[1].m_Gradient.m_Stops[0].m_Color".to_owned(), ColorValue::Bytes(Color::rgb(7, 8, 9))),
        ]
    );
}

#[test]
fn colours_are_set_in_their_stored_form() {
    let mut p = colourful();
    let before = p.write().unwrap();
    let path = |s: &str| s.parse::<Path>().unwrap();
    // The same colour changes nothing; the opaque form of a three-component colour is the same colour.
    p.set_color(&path("m_Initializers[0].m_ColorMin"), ColorValue::Bytes(Color::rgba(10, 20, 30, 255))).unwrap();
    assert_eq!(p.write().unwrap(), before);
    p.set_color(&path("m_Initializers[0].m_ColorMin"), ColorValue::Bytes(Color::rgb(1, 1, 1))).unwrap();
    p.set_color(&path("m_Operators[0].m_InputValue.m_Gradient.m_Stops[1].m_Color"), ColorValue::Bytes(Color::rgb(9, 9, 9))).unwrap();
    p.set_color(&path("m_Initializers[1].m_InputValue.m_vLiteralValue"), ColorValue::Unit([0.25, 0.0, 1.0])).unwrap();
    let back = ParticleFile::read(&p.write().unwrap()).unwrap();
    let sites: Vec<ColorValue> = back.system().colors().unwrap().into_iter().map(|s| s.value).collect();
    assert_eq!(sites[1], ColorValue::Bytes(Color::rgb(1, 1, 1)));
    // Four stored components stay four.
    assert_eq!(sites[4], ColorValue::Bytes(Color::rgba(9, 9, 9, 255)));
    assert!(matches!(sites[4], ColorValue::Bytes(Color { alpha: Some(255), .. })));
    assert_eq!(sites[2], ColorValue::Unit([0.25, 0.0, 1.0]));
    assert!(matches!(p.set_color(&path("m_Initializers[0].m_ColorMin"), ColorValue::Unit([1.0; 3])), Err(ValueError::WrongType { .. })));
    assert!(p.set_color(&path("m_Operators[1].m_InputValue"), ColorValue::Unit([1.0; 3])).is_err());
}

#[test]
#[ignore = "reads the installed game"]
fn colour_sites_of_the_game() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut files = [0usize; 2];
    corpus.for_each(&filter, |item| {
        let Ok(mut p) = ParticleFile::read(item.bytes) else { return };
        if p.upgrade().is_err() {
            return;
        }
        let sites = p.system().colors().unwrap_or_else(|e| panic!("{}: {e}", item.path));
        files[0] += 1;
        files[1] += usize::from(!sites.is_empty());
        for s in sites {
            let kind = match s.value {
                ColorValue::Bytes(_) => "bytes",
                ColorValue::Unit(_) => "unit",
            };
            *kinds.entry(format!("{kind} {}.{}", s.class, s.field)).or_default() += 1;
        }
    });
    println!("{} of {} files have colours", files[1], files[0]);
    let mut sorted: Vec<_> = kinds.into_iter().collect();
    sorted.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for (k, n) in sorted.iter().take(40) {
        println!("{n:7} {k}");
    }
    println!("{} kinds", sorted.len());
}
