//! Which control points functions say they read and set.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle::schema::{schema, Type};
use s2_particle_sim::{PointKind, PointUse};

/// `field point[.component] kind`, then `r`, `w` and `c` for the children's.
fn text(u: &PointUse) -> String {
    let component = u.component.map_or(String::new(), |c| format!(".{c}"));
    let does: String = [(u.reads, 'r'), (u.sets, 'w'), (u.of_children, 'c')].into_iter().filter(|(is, _)| *is).map(|(_, c)| c).collect();
    format!("{} {}{component} {:?} {does}", u.field, u.point, u.kind)
}

fn uses(list: &str, name: &str, members: Vec<(&str, Node)>) -> Vec<String> {
    let p = program(&effect(vec![(list, arr(vec![class(name, members)]))]));
    p.report().functions[0].points.iter().map(text).collect()
}

fn point(kind: &str, members: Vec<(&str, Node)>) -> Node {
    obj([("m_nType", s(kind))].into_iter().chain(members).collect())
}

#[test]
fn a_function_names_its_points() {
    let members = vec![
        ("m_nOutputCP", int(3)),
        ("m_nOutVectorField", int(1)),
        ("m_flInput1", point("PF_TYPE_CONTROL_POINT_COMPONENT", vec![("m_nControlPoint", int(5)), ("m_nVectorComponent", int(2))])),
    ];
    assert_eq!(uses("m_PreEmissionOperators", "C_OP_SetControlPointFieldToScalarExpression", members), ["m_nOutputCP 3.1 Value rw", "m_flInput1 5.2 Value r"]);
    // A negative component is none here.
    assert_eq!(uses("m_PreEmissionOperators", "C_OP_SetControlPointFieldToScalarExpression", vec![("m_nOutVectorField", int(-1))]), [""; 0]);
    let members = vec![("m_nFirstControlPoint", int(4)), ("m_nNumControlPoints", int(2)), ("m_bSetOrientation", yes())];
    assert_eq!(uses("m_Operators", "C_OP_SetChildControlPoints", members), ["m_nFirstControlPoint 4 Placement wc", "m_nFirstControlPoint 5 Placement wc"]);
    let path = obj(vec![("m_nStartControlPointNumber", int(6)), ("m_nEndControlPointNumber", int(4))]);
    let members = vec![("m_PathParams", path), ("m_bCPPairs", yes())];
    let ends = ["m_PathParams.m_nStartControlPointNumber 6 Position r", "m_PathParams.m_nEndControlPointNumber 4 Position r"];
    let between = [ends[0], ends[1], "m_PathParams 5 Position r"];
    assert_eq!(uses("m_Initializers", "C_INIT_CreateSequentialPathV2", members.clone()), between);
    assert_eq!(uses("m_Initializers", "C_INIT_CreateSequentialPath", members), ends);
}

#[test]
fn a_component_that_is_none_reads_the_whole_point() {
    let input = |c| {
        let from = vec![("m_nControlPoint", int(5)), ("m_nVectorComponent", int(c))];
        uses("m_Initializers", "C_INIT_InitFloat", vec![("m_InputValue", point("PF_TYPE_CONTROL_POINT_COMPONENT", from))])
    };
    assert_eq!([-1, 0, 2, 3].map(input).concat(), ["5", "5.0", "5.2", "5"].map(|p| format!("m_InputValue {p} Value r")));
    let scalar = |c| uses("m_Operators", "C_OP_RemapCPtoScalar", vec![("m_nCPInput", int(4)), ("m_nField", int(c)), ("m_nFieldOutput", int(3))]);
    assert_eq!([-1, 1, 3].map(scalar).concat(), ["4", "4.1", "4"].map(|p| format!("m_nCPInput {p} Value r")));
    let lag = |c| uses("m_PreEmissionOperators", "C_OP_LagCompensation", vec![("m_nLatencyCP", int(2)), ("m_nLatencyCPField", int(c))]);
    assert_eq!([-1, 1].map(lag).concat(), ["m_nLatencyCP 2 Value r", "m_nLatencyCP 2.1 Value r"]);
    // Nothing is set by a number that is none.
    let both = vec![("m_nOutputCP", int(3)), ("m_nOutVectorField", int(3))];
    assert_eq!(uses("m_PreEmissionOperators", "C_OP_SetControlPointFieldToScalarExpression", both), ["m_nOutputCP 3 Value r"]);
}

#[test]
fn a_remapped_part_blends_from_the_field_of_the_input() {
    let remap = |from, to| {
        let points = [("m_nInputControlPoint", int(1)), ("m_nOutputControlPoint", int(3))];
        let fields = [("m_nInputField", int(from)), ("m_nOutputField", int(to))];
        uses("m_PreEmissionOperators", "C_OP_RemapCPtoCP", points.into_iter().chain(fields).collect())
    };
    let input = "m_nInputControlPoint 1 Position r";
    assert_eq!(remap(1, 1), [input, "m_nOutputControlPoint 3.1 Value rw"]);
    assert_eq!(remap(2, 0), [input, "m_nOutputControlPoint 3.2 Value r", "m_nOutputControlPoint 3.0 Value w"]);
}

#[test]
fn an_input_names_the_points_it_takes_from() {
    let value = |cp| point("PVEC_TYPE_CP_VALUE", vec![("m_nControlPoint", int(cp))]);
    let set = |field: i64| uses("m_Initializers", "C_INIT_InitVec", vec![("m_InputValue", value(2)), ("m_nOutputField", int(field))]);
    assert_eq!([set(6), set(0), set(21), set(16)].map(|u| u[0].clone()), ["Color", "Position", "Direction", "Value"].map(|k| format!("m_InputValue 2 {k} r")));
    // The transform a class starts from is control point 0 when the file has none.
    assert_eq!(uses("m_Initializers", "C_INIT_CreateWithinSphereTransform", vec![]), ["m_TransformInput 0 Placement r"]);
    let range = point(
        "PT_TYPE_CONTROL_POINT_RANGE",
        vec![("m_nControlPoint", int(1)), ("m_nControlPointRangeMax", int(2)), ("m_bUseOrientation", Node::new(WireType::False, Val::None))],
    );
    let both = ["m_TransformInput 1 Position r", "m_TransformInput 2 Position r"];
    assert_eq!(uses("m_Initializers", "C_INIT_CreateWithinSphereTransform", vec![("m_TransformInput", range)]), both);
    let delta = point("PVEC_TYPE_CP_DELTA", vec![("m_nControlPoint", int(3)), ("m_nDeltaControlPoint", int(7))]);
    let ends = ["m_InputValue 3 Position r", "m_InputValue 7 Position r"];
    assert_eq!(uses("m_Initializers", "C_INIT_InitVec", vec![("m_InputValue", delta)]), ends);
}

#[test]
fn a_renderer_names_what_it_is_lit_and_hidden_by() {
    let lit = |members| uses("m_Renderers", "C_OP_RenderSprites", members);
    let none = lit(vec![]);
    assert!(none.iter().all(|u| !u.contains("m_nCPin")), "{none:?}");
    let by = obj(vec![("m_nCPin", int(1)), ("m_flDotInputMax", num(1.0))]);
    let color = point("PVEC_TYPE_CP_VALUE", vec![("m_nControlPoint", int(9))]);
    let all = lit(vec![("VisibilityInputs", by), ("m_nLightingControlPoint", int(3)), ("m_vecColorScale", color)]);
    for want in ["VisibilityInputs.m_nCPin 1 Placement r", "m_nLightingControlPoint 3 Position r", "m_vecColorScale 9 Color r"] {
        assert!(all.iter().any(|u| u == want), "{want} is not in {all:?}");
    }
}

#[test]
fn the_system_names_points_too() {
    let e = effect(vec![("m_flCullRadius", num(8.0)), ("m_nCullControlPoint", int(2)), ("m_nSkipRenderControlPoint", int(11))]);
    let p = program(&e);
    assert_eq!(p.report().points().map(text).collect::<Vec<_>>(), ["m_nCullControlPoint 2 Position r", "m_nSkipRenderControlPoint 11 Value r"]);
    assert_eq!([PointKind::Color, PointKind::Scale, PointKind::Placement].map(PointKind::usual), [[255.0; 3], [1.0; 3], [0.0; 3]]);
}

#[test]
fn only_functions_the_engine_runs_count() {
    let off = class("C_INIT_CreateWithinSphereTransform", vec![("m_bDisableOperator", yes())]);
    let p = program(&effect(vec![("m_Initializers", arr(vec![off]))]));
    assert_eq!((p.report().functions[0].points.len(), p.report().points().count()), (1, 0));
}

/// Goes through every class with its switches off and on; a field the class does not have would stop it.
#[test]
fn every_class_can_be_asked() {
    let mut named = 0;
    for c in schema().classes.iter().filter(|c| c.is_function() && c.name.starts_with("C_")) {
        let Some(list) = c.list else { continue };
        let switches: Vec<_> =
            schema().fields(c.name).into_iter().filter(|(_, f)| f.ty == Type::Bool && f.name != "m_bDisableOperator").map(|(_, f)| (f.name, yes())).collect();
        for members in [vec![], switches] {
            named += usize::from(!uses(list.key(), c.name, members).is_empty());
        }
    }
    assert!(named > 200, "{named}");
}
