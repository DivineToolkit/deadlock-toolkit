//! Which fields of a class are control points: what each says of itself in its slot 14.

use super::{Does, Found, PointKind};
use PointKind::{Color, Model, Orientation, Placement, Position, Scale, Snapshot, Value, Velocity};

const READS: Does = Does { reads: true, sets: false, of_children: false };
const SETS: Does = Does { reads: false, sets: true, of_children: false };
const BOTH: Does = Does { reads: true, sets: true, of_children: false };
const SETS_CHILDREN: Does = Does { reads: false, sets: true, of_children: true };
const BOTH_CHILDREN: Does = Does { reads: true, sets: true, of_children: true };

/// One field that names a control point, whatever else is set.
struct Row {
    field: &'static str,
    /// The field that names the component.
    component: Option<&'static str>,
    kind: PointKind,
    does: Does,
}

const fn whole(field: &'static str, kind: PointKind, does: Does) -> Row {
    Row { field, component: None, kind, does }
}

const fn part(field: &'static str, component: &'static str, kind: PointKind, does: Does) -> Row {
    Row { field, component: Some(component), kind, does }
}

const PLAIN: &[(&[&str], &[Row])] = &[
    (&["C_INIT_ChaoticAttractor"], &[whole("m_nBaseCP", Placement, READS)]),
    (&["C_INIT_CreateOnModelAtHeight"], &[whole("m_nControlPointNumber", Placement, READS), whole("m_nHeightCP", Position, READS)]),
    (&["C_INIT_DistanceCull", "C_OP_DistanceCull", "C_OP_LockPoints", "C_OP_RemapCPVelocityToVector"], &[whole("m_nControlPoint", Position, READS)]),
    (&["C_INIT_DistanceToCPInit"], &[whole("m_nStartCP", Position, READS)]),
    (
        &["C_INIT_GlobalScale", "C_INIT_PositionWarp", "C_INIT_PositionWarpScalar"],
        &[whole("m_nControlPointNumber", Placement, READS), whole("m_nScaleControlPointNumber", Scale, READS)],
    ),
    (
        &["C_INIT_InheritVelocity", "C_INIT_SetHitboxToClosest", "C_INIT_SetHitboxToModel", "C_OP_DampenToCP", "C_OP_ForceBasedOnDistanceToPlane"],
        &[whole("m_nControlPointNumber", Position, READS)],
    ),
    (
        &["C_INIT_InitFromCPSnapshot", "C_OP_SetFromCPSnapshot", "C_OP_VectorFieldSnapshot"],
        &[whole("m_nControlPointNumber", Snapshot, READS), whole("m_nLocalSpaceCP", Placement, READS)],
    ),
    (
        &["C_INIT_InitFromVectorFieldSnapshot"],
        &[whole("m_nControlPointNumber", Snapshot, READS), whole("m_nLocalSpaceCP", Placement, READS), whole("m_nWeightUpdateCP", Position, READS)],
    ),
    (
        &["C_INIT_InitSkinnedPositionFromCPSnapshot", "C_OP_MovementMoveAlongSkinnedCPSnapshot", "C_OP_MovementSkinnedPositionFromCPSnapshot"],
        &[whole("m_nControlPointNumber", Model, READS), whole("m_nSnapshotControlPointNumber", Snapshot, READS)],
    ),
    (
        &[
            "C_INIT_InitialSequenceFromModel",
            "C_INIT_InitialVelocityFromHitbox",
            "C_INIT_ModelCull",
            "C_OP_SequenceFromModel",
            "C_OP_SnapshotRigidSkinToBones",
            "C_OP_SnapshotSkinToBones",
        ],
        &[whole("m_nControlPointNumber", Model, READS)],
    ),
    (&["C_INIT_MoveBetweenPoints"], &[whole("m_nEndControlPointNumber", Position, READS)]),
    (
        &["C_INIT_Orient2DRelToCP", "C_OP_MovementLoopInsideSphere", "C_OP_Orient2DRelToCP", "C_OP_RemapDirectionToCPToVector"],
        &[whole("m_nCP", Position, READS)],
    ),
    (&["C_INIT_PlaneCull"], &[whole("m_nControlPoint", Placement, READS)]),
    (&["C_INIT_RadiusFromCPObject"], &[whole("m_nControlPoint", Model, READS)]),
    (
        &[
            "C_INIT_RemapParticleCountToNamedModelBodyPartScalar",
            "C_INIT_RemapParticleCountToNamedModelElementScalar",
            "C_INIT_RemapParticleCountToNamedModelMeshGroupScalar",
            "C_INIT_RemapParticleCountToNamedModelSequenceScalar",
            "C_INIT_RemapParticleCountToScalar",
        ],
        &[part("m_nScaleControlPoint", "m_nScaleControlPointField", Scale, READS)],
    ),
    (&["C_INIT_RtEnvCull", "C_OP_RtEnvCull"], &[whole("m_nRTEnvCP", Value, READS)]),
    (
        &["C_INIT_SetRigidAttachment", "C_OP_CPVelocityForce", "C_OP_DragRelativeToPlane", "C_OP_LerpToInitialPosition", "C_OP_NormalLock", "C_OP_SetToCP"],
        &[whole("m_nControlPointNumber", Placement, READS)],
    ),
    (&["C_INIT_VelocityRandom", "C_OP_RemapControlPointDirectionToVector"], &[whole("m_nControlPointNumber", Orientation, READS)]),
    (&["C_OP_BoxConstraint", "C_OP_MovementMaintainOffset", "C_OP_PerParticleForce"], &[whole("m_nCP", Placement, READS)]),
    (
        &["C_OP_CPOffsetToPercentageBetweenCPs"],
        &[
            whole("m_nStartCP", Position, READS),
            whole("m_nEndCP", Position, READS),
            whole("m_nOffsetCP", Position, READS),
            whole("m_nInputCP", Position, READS),
            whole("m_nOuputCP", Position, SETS),
        ],
    ),
    (&["C_OP_ChladniWave"], &[whole("m_nLocalSpaceControlPoint", Placement, READS)]),
    (
        &["C_OP_ConnectParentParticleToNearest"],
        &[whole("m_nFirstControlPoint", Placement, SETS_CHILDREN), whole("m_nSecondControlPoint", Placement, SETS_CHILDREN)],
    ),
    (
        &["C_OP_ConstrainDistanceToPath"],
        &[
            whole("m_PathParameters.m_nStartControlPointNumber", Position, READS),
            whole("m_PathParameters.m_nMidControlPointNumber", Position, READS),
            whole("m_PathParameters.m_nEndControlPointNumber", Position, READS),
        ],
    ),
    (
        &["C_OP_ContinuousEmitter", "C_OP_DecayMaintainCount", "C_OP_InstantaneousEmitter", "C_OP_MaintainEmitter"],
        &[whole("m_nSnapshotControlPoint", Snapshot, READS)],
    ),
    (
        &["C_OP_ControlPointToRadialScreenSpace"],
        &[whole("m_nCPIn", Position, READS), part("m_nCPOut", "m_nCPOutField", Value, SETS), whole("m_nCPSSPosOut", Value, SETS)],
    ),
    (
        &["C_OP_ControlpointLight"],
        &[
            whole("m_nControlPoint1", Position, READS),
            whole("m_nControlPoint2", Position, READS),
            whole("m_nControlPoint3", Position, READS),
            whole("m_nControlPoint4", Position, READS),
        ],
    ),
    (&["C_OP_CycleScalar"], &[part("m_nCPScale", "m_nCPFieldMin", Scale, READS), part("m_nCPScale", "m_nCPFieldMax", Scale, READS)]),
    (
        &["C_OP_DistanceBetweenCPsToCP"],
        &[whole("m_nStartCP", Position, READS), whole("m_nEndCP", Position, READS), part("m_nOutputCP", "m_nOutputCPField", Value, SETS)],
    ),
    (&["C_OP_DriveCPFromGlobalSoundFloat"], &[part("m_nOutputControlPoint", "m_nOutputField", Value, SETS)]),
    (
        &["C_OP_LightningSnapshotGenerator"],
        &[
            whole("m_PathParams.m_nStartControlPointNumber", Position, READS),
            whole("m_PathParams.m_nMidControlPointNumber", Position, READS),
            whole("m_nCPSnapshot", Snapshot, SETS),
        ],
    ),
    (&["C_OP_LocalAccelerationForce"], &[whole("m_nCP", Placement, READS), whole("m_nScaleCP", Scale, READS)]),
    (
        &["C_OP_MaintainSequentialPath"],
        &[
            whole("m_PathParams.m_nStartControlPointNumber", Position, READS),
            whole("m_PathParams.m_nMidControlPointNumber", Position, READS),
            whole("m_PathParams.m_nEndControlPointNumber", Position, READS),
        ],
    ),
    (&["C_OP_ModelSurfaceSnapshotGenerator", "C_OP_MultiSegmentDisplaySnapshotGenerator"], &[whole("m_nCPSnapshot", Snapshot, SETS)]),
    (&["C_OP_MovementRigidAttachToCP"], &[whole("m_nControlPointNumber", Placement, READS), part("m_nScaleControlPoint", "m_nScaleCPField", Scale, READS)]),
    (&["C_OP_NoiseEmitter"], &[part("m_nScaleControlPoint", "m_nScaleControlPointField", Scale, READS), whole("m_nWorldNoisePoint", Position, READS)]),
    (
        &["C_OP_PercentageBetweenTransformLerpCPs"],
        &[part("m_nOutputStartCP", "m_nOutputStartField", Value, READS), part("m_nOutputEndCP", "m_nOutputEndField", Value, READS)],
    ),
    (
        &["C_OP_PinParticleToCP"],
        &[
            whole("m_nControlPointNumber", Placement, READS),
            whole("m_nBreakControlPointNumber", Placement, READS),
            whole("m_nBreakControlPointNumber2", Placement, READS),
        ],
    ),
    (&["C_OP_PlaneCull"], &[whole("m_nPlaneControlPoint", Placement, READS)]),
    (&["C_OP_QuantizeCPComponent"], &[part("m_nCPOutput", "m_nOutVectorField", Value, SETS)]),
    (&["C_OP_RampCPLinearRandom"], &[whole("m_nOutControlPointNumber", Value, BOTH)]),
    (
        &["C_OP_RemapAverageHitboxSpeedtoCP"],
        &[
            whole("m_nInControlPointNumber", Position, READS),
            part("m_nOutControlPointNumber", "m_nField", Velocity, SETS),
            whole("m_nHeightControlPointNumber", Position, READS),
        ],
    ),
    (&["C_OP_RemapAverageScalarValuetoCP"], &[part("m_nOutControlPointNumber", "m_nOutVectorField", Value, SETS)]),
    (&["C_OP_RemapBoundingVolumetoCP", "C_OP_RemapVectortoCP"], &[whole("m_nOutControlPointNumber", Value, SETS)]),
    (&["C_OP_RemapControlPointOrientationToRotation"], &[whole("m_nCP", Orientation, READS)]),
    (
        &["C_OP_RemapDistanceToLineSegmentToScalar", "C_OP_RemapDistanceToLineSegmentToVector"],
        &[whole("m_nCP0", Position, READS), whole("m_nCP1", Position, READS)],
    ),
    (
        &["C_OP_RemapDotProductToCP"],
        &[whole("m_nInputCP1", Placement, READS), whole("m_nInputCP2", Placement, READS), part("m_nOutputCP", "m_nOutVectorField", Value, SETS)],
    ),
    (&["C_OP_RemapDotProductToScalar"], &[whole("m_nInputCP1", Placement, READS), whole("m_nInputCP2", Placement, READS)]),
    (&["C_OP_RemapSpeedtoCP"], &[whole("m_nInControlPointNumber", Position, READS), part("m_nOutControlPointNumber", "m_nField", Velocity, SETS)]),
    (&["C_OP_RestartAfterDuration"], &[part("m_nCP", "m_nCPField", Scale, READS)]),
    (
        &["C_OP_RopePathSnapshotGenerator"],
        &[whole("m_nCPPnt", Placement, READS), whole("m_nValidCPPnt", Placement, SETS), whole("m_nCPSnapshot", Snapshot, SETS)],
    ),
    (&["C_OP_SetCPOrientationToDirection"], &[whole("m_nInputControlPoint", Position, READS), whole("m_nOutputControlPoint", Orientation, SETS)]),
    (&["C_OP_SetCPOrientationToGroundNormal"], &[whole("m_nInputCP", Orientation, READS), whole("m_nOutputCP", Orientation, SETS)]),
    (&["C_OP_SetCPOrientationToPointAtCP"], &[whole("m_nInputCP", Position, READS), whole("m_nOutputCP", Placement, BOTH)]),
    (&["C_OP_SetControlPointFieldFromVectorExpression"], &[part("m_nOutputCP", "m_nOutVectorField", Value, SETS)]),
    (&["C_OP_SetControlPointFieldToScalarExpression"], &[part("m_nOutputCP", "m_nOutVectorField", Value, BOTH)]),
    (&["C_OP_SetControlPointFieldToWater"], &[whole("m_nSourceCP", Position, READS), part("m_nDestCP", "m_nCPField", Value, SETS)]),
    (&["C_OP_SetControlPointFromObjectScale"], &[whole("m_nCPInput", Model, READS), whole("m_nCPOutput", Scale, SETS)]),
    (&["C_OP_SetControlPointOrientationToCPVelocity"], &[whole("m_nCPInput", Position, READS), whole("m_nCPOutput", Orientation, SETS)]),
    (&["C_OP_SetControlPointPositionToTimeOfDayValue"], &[whole("m_nControlPointNumber", Value, SETS)]),
    (&["C_OP_SetControlPointRotation"], &[whole("m_nCP", Placement, BOTH), whole("m_nLocalCP", Placement, READS)]),
    (
        &["C_OP_SetControlPointToCPVelocity"],
        &[whole("m_nCPInput", Position, READS), whole("m_nCPOutputVel", Position, SETS), part("m_nCPOutputMag", "m_nCPField", Scale, SETS)],
    ),
    (&["C_OP_SetControlPointToCenter", "C_OP_SetSingleControlPointPosition"], &[whole("m_nCP1", Position, SETS)]),
    (&["C_OP_SetControlPointToHMD", "C_OP_SetControlPointToHand"], &[whole("m_nCP1", Placement, SETS)]),
    (&["C_OP_SetControlPointToVectorExpression"], &[whole("m_nOutputCP", Value, SETS)]),
    (
        &["C_OP_SetControlPointToWaterSurface"],
        &[
            whole("m_nSourceCP", Position, READS),
            whole("m_nDestCP", Position, SETS),
            whole("m_nFlowCP", Position, SETS),
            part("m_nActiveCP", "m_nActiveCPField", Value, SETS),
        ],
    ),
    (&["C_OP_SetPerChildControlPointFromAttribute"], &[whole("m_nFirstControlPoint", Position, BOTH_CHILDREN)]),
    (
        &["C_OP_TeleportBeam"],
        &[
            whole("m_nCPPosition", Position, READS),
            whole("m_nCPVelocity", Value, READS),
            whole("m_nCPMisc", Value, READS),
            whole("m_nCPColor", Value, READS),
            whole("m_nCPInvalidColor", Value, READS),
            whole("m_nCPExtraArcData", Value, READS),
        ],
    ),
    (&["C_OP_VelocityMatchingForce"], &[whole("m_nCPBroadcast", Placement, READS)]),
    (&["C_OP_ModelCull", "C_OP_ModelDampenMovement"], &[whole("m_nControlPointNumber", Model, READS)]),
    (&["C_OP_RenderVRHapticEvent"], &[whole("m_nOutputHandCP", Value, READS)]),
];

/// Adds the control points a class names by number.
pub(super) fn add(found: &mut Found<'_>, behavior_version: i64) {
    let class = found.object.class();
    for row in PLAIN.iter().filter(|(classes, _)| classes.contains(&class.name)).flat_map(|(_, rows)| rows.iter()) {
        match row.component {
            Some(component) => found.part(row.field, component, row.kind, row.does),
            None => found.whole(row.field, row.kind, row.does),
        }
    }
    conditional(found, class.name, behavior_version);
    if super::is_a(found.object, "CBaseRendererSource2") {
        found.whole("m_nLightingControlPoint", Position, READS);
        found.whole("m_nHSVShiftControlPoint", Value, READS);
    }
    if super::is_a(found.object, "CParticleFunctionRenderer") {
        let turned = found.float("VisibilityInputs.m_flDotInputMin") != found.float("VisibilityInputs.m_flDotInputMax");
        found.whole("VisibilityInputs.m_nCPin", place(turned), READS);
    }
}

fn place(turned: bool) -> PointKind {
    if turned {
        Placement
    } else {
        Position
    }
}

/// The points strictly between the ends of a path, when it goes through them.
fn path(found: &mut Found<'_>, through: bool, either_way: bool) {
    let [start, mid, end] = ["m_nStartControlPointNumber", "m_nMidControlPointNumber", "m_nEndControlPointNumber"].map(|f| format!("m_PathParams.{f}"));
    for field in [&start, &mid, &end] {
        found.whole(field, Position, READS);
    }
    if through {
        let (a, b) = (found.int(&start), found.int(&end));
        let (a, b) = if either_way { (a.min(b), a.max(b)) } else { (a, b) };
        found.range("m_PathParams", a + 1..b, Position, READS);
    }
}

fn points(found: &mut Found<'_>) {
    for (i, o) in found.object.objects("m_pointList").into_iter().flatten().enumerate() {
        let one = Found { object: o, uses: Vec::new() };
        found.add(&format!("m_pointList[{i}].m_nControlPoint"), one.int("m_nControlPoint"), None, place(one.is("m_bLocalCoords")), READS);
    }
}

fn conditional(f: &mut Found<'_>, class: &str, behavior_version: i64) {
    match class {
        "C_INIT_CreateAlongPath" => path(f, f.is("m_bUseRandomCPs"), false),
        "C_INIT_CreateSequentialPath" | "C_OP_LockToSavedSequentialPath" => path(f, f.is("m_bCPPairs"), false),
        "C_INIT_CreateSequentialPathV2" | "C_OP_LockToSavedSequentialPathV2" => path(f, f.is("m_bCPPairs"), true),
        // Its path ends at 1 when the file does not say where, unlike every other.
        "C_OP_LightningSnapshotGenerator" => {
            let end = "m_nEndControlPointNumber";
            let stored = f.object.object("m_PathParams").is_ok_and(|p| p.stored().any(|(name, _)| name == end));
            let end = format!("m_PathParams.{end}");
            f.add(&end, if stored { f.int(&end) } else { 1 }, None, Position, READS);
        }
        "C_INIT_CreateFromCPs" => f.range("m_nMinCP", f.int("m_nMinCP")..f.int("m_nMaxCP") + 1, Position, READS),
        "C_INIT_CreateOnGrid" | "C_INIT_CreateWithinBox" => f.whole("m_nControlPointNumber", place(f.is("m_bLocalSpace")), READS),
        "C_INIT_RemapScalarToVector" => f.whole("m_nControlPointNumber", place(f.is("m_bLocalCoords")), READS),
        "C_INIT_CreateOnModel" => f.add("m_nHitboxValueFromControlPointIndex", f.int("m_nHitboxValueFromControlPointIndex"), Some(0), Value, READS),
        "C_INIT_CreatePhyllotaxis" => {
            f.whole("m_nControlPointNumber", Placement, READS);
            f.part("m_nScaleCP", "m_nComponent", Scale, READS);
        }
        "C_INIT_InitialRepulsionVelocity" if !f.is("m_bPerParticle") => {
            let point = f.int("m_nControlPointNumber");
            if f.is("m_bInherit") {
                f.add("m_nControlPointNumber", point, None, Value, READS);
                f.add("m_nControlPointNumber", point + 1, None, Value, READS);
            } else {
                f.add("m_nControlPointNumber", point, None, Position, READS);
            }
            // The engine names point 0 too when there is none.
            if f.int("m_nChildCP") >= 0 {
                f.range("m_nChildCP", f.int("m_nChildCP")..f.int("m_nChildCP") + 2, Position, SETS_CHILDREN);
            }
        }
        "C_INIT_NormalOffset" if f.is("m_bLocalCoords") => f.whole("m_nControlPointNumber", Placement, READS),
        "C_INIT_PointList" | "C_OP_LockToPointList" | "C_OP_ConstrainDistanceToUserSpecifiedPath" => points(f),
        "C_INIT_PositionOffsetToCP" => {
            f.whole("m_nControlPointNumberStart", Position, READS);
            f.whole("m_nControlPointNumberEnd", place(f.is("m_bLocalCoords")), READS);
        }
        "C_INIT_PositionPlaceOnGround" => {
            f.whole("m_nIgnoreCP", Model, READS);
            f.whole("m_nPreserveOffsetCP", Placement, READS);
        }
        "C_INIT_RandomColor" if f.float("m_flTintPerc") != 0.0 => f.whole("m_nTintCP", Position, READS),
        "C_INIT_SequenceFromCP" => f.whole("m_nCP", Value, READS),
        "C_INIT_VelocityRadialRandom" => {
            let scaled = matches!(f.value("m_vecLocalCoordinateSystemSpeedScale"), Some(super::Value::Vector(v)) if v != [1.0; 3]);
            f.whole("m_nControlPointNumber", place(scaled), READS);
        }
        "C_OP_CalculateVectorAttribute" => {
            for (point, scale) in [("m_nControlPointInput1", "m_flControlPointScale1"), ("m_nControlPointInput2", "m_flControlPointScale2")] {
                if f.float(scale) != 0.0 {
                    f.whole(&format!("{point}.m_controlPointNameString"), Position, READS);
                }
            }
        }
        "C_OP_ClientPhysics" => f.whole("m_nControlPoint", Placement, READS),
        "C_OP_HSVShiftToCP" => {
            f.add("m_nColorGemEnableCP", f.int("m_nColorGemEnableCP"), Some(0), Value, READS);
            f.whole("m_nColorCP", Color, READS);
            f.whole("m_nOutputCP", Value, SETS);
        }
        "C_OP_LagCompensation" => {
            f.any_part("m_nDesiredVelocityCP", "m_nDesiredVelocityCPField", Velocity, READS);
            f.any_part("m_nLatencyCP", "m_nLatencyCPField", Value, READS);
        }
        "C_OP_MoveToHitbox" | "C_OP_WorldCollideConstraint" => f.add("", 0, None, Position, READS),
        "C_OP_MovementPlaceOnGround" => {
            for field in ["m_nRefCP1", "m_nRefCP2", "m_nLerpCP", "m_nPreserveOffsetCP"] {
                f.whole(field, Position, READS);
            }
            f.whole("m_nIgnoreCP", Model, READS);
        }
        "C_OP_PlanarConstraint" => match (f.is("m_bGlobalOrigin"), f.is("m_bGlobalNormal")) {
            (true, true) => {}
            (true, false) => f.whole("m_nControlPointNumber", Orientation, READS),
            (false, _) => f.whole("m_nControlPointNumber", Placement, READS),
        },
        "C_OP_RemapCPtoCP" => {
            f.whole("m_nInputControlPoint", Position, READS);
            // It blends from the number of the input's field (`288A70`).
            if f.int("m_nInputField") == f.int("m_nOutputField") {
                f.part("m_nOutputControlPoint", "m_nOutputField", Value, BOTH);
            } else {
                f.part("m_nOutputControlPoint", "m_nInputField", Value, READS);
                f.part("m_nOutputControlPoint", "m_nOutputField", Value, SETS);
            }
        }
        "C_OP_RemapCPtoScalar" => f.any_part("m_nCPInput", "m_nField", PointKind::of(f.int("m_nFieldOutput")), READS),
        "C_OP_RemapCPtoVector" => {
            f.whole("m_nCPInput", PointKind::of(f.int("m_nFieldOutput")), READS);
            f.whole("m_nLocalSpaceCP", Placement, READS);
        }
        "C_OP_SetCPtoVector" => f.whole("m_nCPInput", PointKind::of(f.int("m_nFieldOutput")), READS),
        "C_OP_RemapExternalWindToCP" => {
            f.whole("m_nCP", Position, READS);
            if f.is("m_bSetMagnitude") {
                f.part("m_nCPOutput", "m_nOutVectorField", Value, SETS);
            } else {
                f.whole("m_nCPOutput", Position, SETS);
            }
        }
        "C_OP_RemapModelVolumetoCP" => {
            f.whole("m_nInControlPointNumber", Model, READS);
            match f.int("m_nBBoxType") {
                1 => f.whole("m_nOutControlPointNumber", Value, SETS),
                2 => {
                    f.whole("m_nOutControlPointNumber", Value, SETS);
                    f.whole("m_nOutControlPointMaxNumber", Value, SETS);
                }
                0 | 3 | 4 => f.part("m_nOutControlPointNumber", "m_nField", Value, SETS),
                _ => {}
            }
        }
        "C_OP_RenderBlobs" | "C_OP_RenderGpuImplicit" => f.whole("m_nScaleCP", Scale, READS),
        "C_OP_RenderDeferredLight" => f.whole("m_nHSVShiftControlPoint", Value, READS),
        "C_OP_RenderMaterialProxy" => f.whole("m_nMaterialControlPoint", Model, READS),
        "C_OP_RenderModels" => f.whole("m_nModelScaleCP", Scale, READS),
        "C_OP_RenderRopes" => {
            let scales = ["m_flScaleVSizeByControlPointDistance", "m_flScaleVScrollByControlPointDistance", "m_flScaleVOffsetByControlPointDistance"];
            if scales.iter().any(|s| f.float(s) > 0.0) && f.int("m_nScaleCP1") > -1 && f.int("m_nScaleCP2") > -1 {
                f.whole("m_nScaleCP1", Position, READS);
                f.whole("m_nScaleCP2", Position, READS);
            }
            f.whole("m_nTextureVParamsCP", Position, READS);
        }
        "C_OP_RenderScreenShake" => f.whole("m_nFilterCP", Model, READS),
        "C_OP_RenderSound" => f.whole("m_nCPReference", Position, READS),
        "C_OP_RenderSprites" | "C_OP_RenderTrails" => f.whole("m_nOrientationControlPoint", Orientation, READS),
        "C_OP_RenderTreeShake" => f.whole("m_nControlPointForLinearDirection", Orientation, READS),
        "C_OP_SetChildControlPoints" => {
            let first = f.int("m_nFirstControlPoint");
            let kind = place(f.is("m_bSetOrientation"));
            f.range("m_nFirstControlPoint", first..first + f.int("m_nNumControlPoints"), kind, SETS_CHILDREN);
        }
        "C_OP_SetPerChildControlPoint" => f.whole("m_nFirstControlPoint", place(f.is("m_bSetOrientation")), SETS_CHILDREN),
        "C_OP_SetParentControlPointsToChildCP" => {
            let (first, kind) = (f.int("m_nFirstSourcePoint"), place(f.is("m_bSetOrientation")));
            let many = f.int("m_nNumControlPoints");
            f.range("m_nFirstSourcePoint", first..first + many, kind, READS);
            if many > 0 {
                f.whole("m_nChildControlPoint", kind, SETS_CHILDREN);
            }
        }
        "C_OP_SetControlPointOrientation" => {
            if !f.is("m_bUseWorldLocation") {
                f.whole("m_nHeadLocation", Placement, READS);
            }
            f.whole("m_nCP", Orientation, BOTH);
        }
        "C_OP_SetControlPointPositionToRandomActiveCP" => {
            f.range("m_nHeadLocationMin", f.int("m_nHeadLocationMin")..f.int("m_nHeadLocationMax"), Placement, READS);
            f.whole("m_nCP1", Position, SETS);
        }
        "C_OP_SetControlPointPositions" => {
            if !f.is("m_bUseWorldLocation") {
                // A position to the engine's list, though the numbers go along its axes.
                f.whole("m_nHeadLocation", Placement, READS);
            }
            let kind = place(f.is("m_bOrient"));
            ["m_nCP1", "m_nCP2", "m_nCP3", "m_nCP4"].into_iter().for_each(|p| f.whole(p, kind, SETS));
        }
        "C_OP_SetControlPointToImpactPoint" => {
            let down = matches!(f.value("m_vecTraceDir"), Some(super::Value::Vector(v)) if v != [0.0; 3]);
            f.whole("m_nCPIn", place(!down), READS);
            f.whole("m_nCPOut", Placement, SETS);
        }
        "C_OP_SetControlPointToPlayer" => {
            f.whole("m_nCP1", Placement, SETS);
            if f.int("m_nPosition") == 3 {
                f.part("m_nRadiusCP", "m_nRadiusCPField", Value, SETS);
            }
        }
        "C_OP_SetControlPointsToModelParticles" | "C_OP_SetControlPointsToParticle" => {
            let kind = if class == "C_OP_SetControlPointsToParticle" { place(f.is("m_bSetOrientation")) } else { Model };
            let first = f.int("m_nFirstControlPoint");
            f.range("m_nFirstControlPoint", first..first + f.int("m_nNumControlPoints"), kind, SETS);
        }
        "C_OP_SetGravityToCP" => {
            f.whole("m_nCPInput", Position, READS);
            match (f.is("m_bSetPosition"), f.is("m_bSetOrientation")) {
                (true, turned) => f.whole("m_nCPOutput", place(turned), SETS),
                (false, true) => f.whole("m_nCPOutput", Orientation, SETS),
                (false, false) => {}
            }
        }
        "C_OP_SetRandomControlPointPosition" => {
            let world = f.is("m_bUseWorldLocation");
            f.whole("m_nCP1", place(!world && f.is("m_bOrient")), BOTH);
            if !world {
                f.whole("m_nHeadLocation", Placement, READS);
            }
        }
        "C_OP_TwistAroundAxis" => {
            let local = f.is("m_bLocalSpace");
            if behavior_version < 3 {
                f.whole("m_nControlPointNumber", Position, READS);
                if local {
                    f.add("m_bLocalSpace", 0, None, Orientation, READS);
                }
            } else {
                f.whole("m_nControlPointNumber", place(local), READS);
            }
        }
        "C_OP_WorldTraceConstraint" => {
            f.whole("m_nCP", Position, READS);
            f.whole("m_nIgnoreCP", Model, READS);
        }
        _ => {}
    }
}
