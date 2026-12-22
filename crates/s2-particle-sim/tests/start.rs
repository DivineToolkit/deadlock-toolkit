//! What the files alone say of the control points an effect starts with.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Anchor, ControlPoint, EffectLimits, Origin, PointKind, Start, StartPoint};

fn driver(members: Vec<(&str, Node)>) -> Node {
    obj(members)
}

fn at(point: i64, kind: &str, offset: [f64; 3]) -> Node {
    driver(vec![("m_iControlPoint", int(point)), ("m_iAttachType", s(kind)), ("m_vecOffset", nums(&offset))])
}

fn configurations(all: Vec<(&str, Vec<Node>)>) -> (&'static str, Node) {
    ("m_controlPointConfigurations", arr(all.into_iter().map(|(name, drivers)| obj(vec![("m_name", s(name)), ("m_drivers", arr(drivers))])).collect()))
}

fn component(point: i64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(point))])
}

fn radius(point: i64) -> Node {
    class("C_INIT_InitFloat", vec![("m_InputValue", component(point)), ("m_nOutputField", int(3))])
}

fn sphere(point: i64) -> Node {
    let from = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(point))]);
    class("C_INIT_CreateWithinSphereTransform", vec![("m_TransformInput", from)])
}

fn point(start: &Start, i: usize) -> &StartPoint {
    start.points.iter().find(|p| p.point == i).unwrap_or_else(|| panic!("no point {i} in {start:?}"))
}

#[test]
fn a_configuration_is_picked_by_name() {
    let one = |x| vec![at(1, "PATTACH_WORLDORIGIN", [x, 0.0, 0.0])];
    let p = program(&effect(vec![configurations(vec![("Preview", one(1.0)), ("game", one(2.0)), ("low", one(3.0))])]));
    let x = |name| point(&p.start(name), 1).place.position[0];
    assert_eq!([x(None), x(Some("game")), x(Some("LOW")), x(Some("other"))], [1.0, 2.0, 3.0, 2.0]);
    let p = program(&effect(vec![configurations(vec![("low", one(3.0))])]));
    assert_eq!(p.start(None).configuration, None);
    assert_eq!(p.start(None).points.iter().map(|p| (p.point, p.origin)).collect::<Vec<_>>(), [(0, Origin::Default)]);
}

#[test]
fn a_driver_without_anything_follows_the_model() {
    let p = program(&effect(vec![configurations(vec![(
        "preview",
        vec![at(1, "PATTACH_WORLDORIGIN", [5.0; 3]), at(1, "PATTACH_POINT", [6.0; 3]), driver(vec![])],
    )])]));
    let start = p.start(None);
    let first = point(&start, 0);
    assert_eq!((first.origin, first.anchor.clone(), first.follows, first.place), (Origin::File, Anchor::Model, true, ControlPoint::default()));
    // The later of two for one point; without a name an attachment is the model's place.
    let second = point(&start, 1);
    assert_eq!((second.anchor.clone(), second.follows, second.place.position), (Anchor::Model, false, [6.0; 3]));
}

#[test]
fn an_anchor_carries_the_point() {
    let turned = ControlPoint { position: [10.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    let kinds = ["PATTACH_WORLDORIGIN", "PATTACH_ABSORIGIN_FOLLOW", "PATTACH_ROOTBONE_FOLLOW", "PATTACH_CENTER_FOLLOW", "PATTACH_WATERWAKE"];
    let drivers = kinds.iter().enumerate().map(|(i, k)| at(i as i64, k, [2.0, 0.0, 3.0])).collect();
    let start = program(&effect(vec![configurations(vec![("preview", drivers)])])).start(None);
    let places: Vec<_> = start.points.iter().map(|p| p.at(&turned)).collect();
    let positions = [[2.0, 0.0, 3.0], [10.0, 2.0, 3.0], [10.0, 0.0, 0.0], [12.0, 0.0, 3.0], [10.0, 0.0, 3.0]];
    assert_eq!(places.iter().map(|p| p.position).collect::<Vec<_>>(), positions);
    assert_eq!((places[0].forward, places[1].forward, places[3].forward), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]));
    let hand = obj(vec![("m_iAttachType", s("PATTACH_POINT_FOLLOW")), ("m_attachmentName", s("hand_l")), ("m_angOffset", nums(&[0.0, 90.0, 0.0]))]);
    let start = program(&effect(vec![configurations(vec![("preview", vec![hand])])])).start(None);
    let hand = point(&start, 0);
    assert_eq!(hand.anchor, Anchor::Attachment("hand_l".to_owned()));
    let forward = hand.at(&turned).forward;
    assert!((forward[0] + 1.0).abs() < 1e-5 && forward[1].abs() < 1e-5, "{forward:?}");
}

#[test]
fn numbers_are_told_from_places() {
    let drivers = vec![at(1, "PATTACH_WORLDORIGIN", [300.0, 0.0, 0.0]), at(2, "PATTACH_WORLDORIGIN", [64.0, 0.0, 0.0])];
    let p = program(&effect(vec![configurations(vec![("preview", drivers)]), ("m_Initializers", arr(vec![radius(1), sphere(2), radius(3)]))]));
    let start = p.start(None);
    assert!(point(&start, 1).is_value() && !point(&start, 2).is_value());
    let open = point(&start, 3);
    assert_eq!((open.origin, open.is_value(), &open.kinds[..], open.place), (Origin::Unknown, true, &[PointKind::Value][..], ControlPoint::default()));
}

#[test]
fn what_the_effect_sets_is_not_open() {
    let set = class("C_OP_SetSingleControlPointPosition", vec![("m_nCP1", int(4))]);
    let part = class("C_OP_SetControlPointFieldToScalarExpression", vec![("m_nOutputCP", int(5)), ("m_nOutVectorField", int(0))]);
    let of_child = class("C_OP_SetChildControlPoints", vec![("m_nFirstControlPoint", int(7)), ("m_nNumControlPoints", int(1))]);
    let child = effect(vec![("m_Initializers", arr(vec![sphere(4), radius(7), radius(8)]))]);
    let root = effect(vec![
        ("m_PreEmissionOperators", arr(vec![set, part])),
        ("m_Operators", arr(vec![of_child])),
        // Point 5 has only its first component from the effect, point 7 only in the child.
        ("m_Initializers", arr(vec![sphere(4), radius(5), sphere(5), sphere(7)])),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("child"))])])),
    ]);
    let effect = load_effect(&vec![("root", root), ("child", child)], EffectLimits::default()).unwrap();
    let open: Vec<_> = effect.start(None).points.into_iter().filter(|p| p.origin == Origin::Unknown).map(|p| p.point).collect();
    assert_eq!(open, [5, 7, 8]);
}
