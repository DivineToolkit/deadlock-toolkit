// Draws a model at each particle.
use std::collections::BTreeSet;

use s2_particle_sim::draw::{tinted, DrawCx, Meshes, ModelBatch, ModelRecord, ModelSettings};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderModels",
    list: List::Renderers,
    engine: &[0x49F60, 0x2E7400, 0x2E7860, 0x2E8BC0, 0x2E91F0, 0x2E9C30, 0x2EE000, 0x2EB070, 0x2E93F0],
    notes: &[],
    build,
};

/// The model of the control point.
const GIVEN: i32 = -1;
const NONE: i32 = -2;

/// For how many particles at least the engine sets the inputs up anew.
const TOGETHER: usize = 32;

const DEGREES: f32 = f32::from_bits(0x4265_2EE0);

/// What a renderer keeps of its models.
#[derive(Debug, Clone, Default)]
struct Kept {
    /// Where each was last put, by the particle's birth number: the engine's object moves with its particle (`49F60`).
    boxes: Vec<(u64, [Vec3; 2])>,
    /// Where the inputs of the last step began to draw.
    query: i32,
    /// Whether the last step hid them all.
    hidden: bool,
}

struct Models {
    settings: ModelSettings,
    /// The chance of each model of the list, 0 for one that is not there.
    chances: Vec<f32>,
    manual: Option<FloatValue>,
    /// Keeps the model of each particle.
    slot: Attribute,
    shown: FloatValue,
    skin: FloatValue,
    place: Placing,
    animation: Animated,
    /// Only drawn: no light style is shown.
    style_time: FloatValue,
    parts: [Attribute; 2],
    color: Coloring,
    variables: Vec<(Attribute, f32)>,
}

struct Placing {
    offset: VectorValue,
    rotation: VectorValue,
    scale: VectorValue,
    radius: FloatValue,
    ignore_radius: bool,
    roll: FloatValue,
    scale_point: Option<usize>,
    /// Whether the scale follows the model's own axes.
    local: bool,
    ignore_normal: bool,
    /// Whether the normal is the model's z, otherwise its x.
    normal_up: bool,
}

struct Animated {
    /// What the animation reads whether it uses it or not.
    read: [Attribute; 3],
    rate: FloatValue,
    rate_scale: Option<Attribute>,
    sequence: Option<Attribute>,
    frame: Option<Attribute>,
    from_endcap: bool,
}

struct Coloring {
    scale: VectorValue,
    /// Keeps the model's own colour.
    suppressed: bool,
    blend: i64,
    alpha: FloatValue,
    alpha2: Attribute,
}

/// The inputs that are the same for all particles.
#[derive(Clone, Copy)]
struct Whole {
    radius: f32,
    alpha: f32,
    roll: f32,
    color: Vec3,
}

/// The inputs of one particle.
struct Own {
    rotation: Vec3,
    scale: Vec3,
    offset: Vec3,
    skin: f32,
    rate: f32,
    manual: Option<f32>,
    shown: bool,
}

// The defaults are those of the constructor, `2E7400`.
fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let list = b.objects("m_ModelList", |b| Ok((b.resource("m_model")?, b.float("m_flRelativeProbabilityOfSpawn")?)))?;
    let chances = list.iter().map(|(model, chance)| if model.is_some() { chance.max(0.0) } else { 0.0 }).collect();
    let variables =
        b.objects("m_MaterialVars", |b| Ok((b.text_or("m_strVariable", String::new())?, b.attribute("m_nVariableField")?, b.float("m_flScale")?)))?;
    let meshes = match b.choice("m_nSubModelFieldType")? {
        0 => Meshes::BodyGroup,
        1 => Meshes::Group,
        2 => Meshes::Mask,
        _ => Meshes::Default,
    };
    let apart = b.bool("m_bDoNotDrawInParticlePass")?;
    let [only_in_glow, only_in_water] = [b.bool_or("m_bOnlyRenderInEffectsBloomPass", false)?, b.bool_or("m_bOnlyRenderInEffectsWaterPass", false)?];
    let settings = ModelSettings {
        interleaved: b.bool("m_bForceDrawInterlevedWithSiblings")?,
        always_in_turn: (only_in_glow || only_in_water || b.is_watched()?) && !apart,
        only_in_glow,
        apart,
        models: list.into_iter().map(|(model, _)| model).collect(),
        point: b.model_input("m_modelInput")?,
        center: b.bool_or("m_bCenterOffset", false)?,
        animated: b.bool_or("m_bAnimated", false)?,
        sequence: b.text_or("m_SequenceName", String::new())?,
        activity: b.text_or("m_ActivityName", String::new())?,
        looping: b.bool_or("m_bForceLoopingAnimation", false)?,
        meshes,
        material: b.resource_or_none("m_hOverrideMaterial")?,
        replaces_all: b.bool("m_bOverrideTranslucentMaterials")?,
        variables: variables.iter().map(|(name, ..)| name.clone()).collect(),
        shadows: !b.bool_or("m_bDisableShadows", false)?,
        cloth: b.bool_or("m_bEnableClothSimulation", false)? && b.bool_or("m_bAnimated", false)?,
    };
    // Cloth moves the bones of animated models only (scene system `17F7B0`).
    b.expect("m_bEnableClothSimulation", !settings.cloth);
    b.ignore_unwatched()?;
    // Only a model that the game gives can be another than the original (`A12F0`).
    let original = b.bool_or("m_bOriginalModel", false)?;
    b.expect("m_bOriginalModel", !original || settings.point.is_none());
    unsupported(b)?;
    let place = placing(b)?;
    let animation = animated(b)?;
    let suppress = b.bool_or("m_bSuppressTint", false)?;
    let scale = b.vector_input("m_vecColorScale")?;
    Ok(Built::renderer(Models {
        settings,
        chances,
        manual: Some(b.float_input("m_flManualModelSelection")?).filter(|v| v.literal() != Some(-1.0)),
        slot: b.model_slot()?,
        shown: b.float_input("m_flRenderFilter")?,
        skin: b.float_input_or("m_nSkin", 0.0)?,
        place,
        animation,
        style_time: b.float_input_or("m_flLightStyleTime", 0.0)?,
        parts: [b.attribute("m_nBodyGroupField")?, b.attribute("m_nSubModelField")?],
        color: Coloring {
            scale,
            suppressed: suppress,
            blend: b.choice("m_nColorBlendType")?,
            alpha: b.float_input("m_flAlphaScale")?,
            alpha2: b.attribute("m_nAlpha2Field")?,
        },
        variables: variables.into_iter().map(|(_, a, scale)| (a, scale)).collect(),
    }))
}

fn placing(b: &mut Build<'_>) -> Result<Placing, BuildError> {
    let radius = b.float_input("m_flRadiusScale")?;
    Ok(Placing {
        offset: b.vector_input_or("m_vecLocalOffset", [0.0; 3])?,
        rotation: b.vector_input_or("m_vecLocalRotation", [0.0; 3])?,
        scale: b.vector_input("m_vecComponentScale")?,
        radius,
        ignore_radius: b.bool_or("m_bIgnoreRadius", false)?,
        roll: b.float_input("m_flRollScale")?,
        scale_point: usize::try_from(b.int("m_nModelScaleCP")?).ok(),
        local: b.bool_or("m_bLocalScale", false)?,
        ignore_normal: b.bool_or("m_bIgnoreNormal", false)?,
        normal_up: b.bool_or("m_bOrientZ", false)?,
    })
}

fn animated(b: &mut Build<'_>) -> Result<Animated, BuildError> {
    let (scales, by_frame) = (b.bool_or("m_bScaleAnimationRate", false)?, b.bool_or("m_bManualAnimFrame", false)?);
    let read = [b.attribute("m_nAnimationField")?, b.attribute("m_nAnimationScaleField")?, b.attribute("m_nManualFrameField")?];
    let [sequence, rate_scale, frame] = read.map(|a| Some(a).filter(|a| *a != Attribute::UNUSED));
    Ok(Animated {
        read,
        sequence,
        rate_scale: rate_scale.filter(|_| scales),
        frame: frame.filter(|_| by_frame),
        rate: b.float_input("m_flAnimationRate")?,
        from_endcap: b.bool_or("m_bResetAnimOnStop", false)?,
    })
}

fn unsupported(b: &mut Build<'_>) -> Result<(), BuildError> {
    for off in ["m_bOnlyRenderInEffectsWaterPass", "m_bOnlyRenderInEffecsGameOverlay"] {
        b.expect_false(off)?;
    }
    for name in ["m_szRenderAttribute", "m_EconSlotName", "m_strLightStyle"] {
        let v = b.text_or(name, String::new())?;
        b.expect(name, v.is_empty());
    }
    b.ignore(&[
        "m_nLOD",
        "m_nSizeCullBloat",
        "m_ClothEffectName",
        "m_bDisableClothGroundCollision",
        "m_bDisableDepthPrepass",
        "m_bAcceptsDecals",
        "m_bUseMixedResolutionRendering",
        "m_bAllowApproximateTransforms",
        "m_bCannotBeRefracted",
    ]);
    Ok(())
}

impl Placing {
    /// The matrix without the way to the model's middle (`2EB070`).
    fn of(&self, cx: &DrawCx<'_>, i: usize, whole: &Whole, own: &Own) -> [[f32; 4]; 3] {
        let p = cx.particles();
        let Own { rotation, scale, offset, .. } = *own;
        let base = if self.ignore_normal { math::IDENTITY_ROWS } else { stand(p.vector(Attribute::NORMAL, i), self.normal_up) };
        let angles = [Attribute::PITCH, Attribute::YAW, Attribute::ROTATION].map(|a| p.float(a, i));
        let angles = math::rows_of_angles([angles[0] * DEGREES, angles[1] * DEGREES, angles[2] * whole.roll * DEGREES]);
        let turned = product(&angles, &math::rows_of_angles(rotation));
        let size = if self.ignore_radius { 1.0 } else { (whole.radius * p.float(Attribute::RADIUS, i)).max(1e-4) };
        let by_point = self.scale_point.map_or([1.0; 3], |point| cx.points().get(point).position);
        let scale: Vec3 = std::array::from_fn(|k| (scale[k] * size * by_point[k]).max(f32::EPSILON));
        let scaled = |rows: [Vec3; 3]| rows.map(|r| math::mul(r, scale));
        let rows = if self.local { scaled(product(&base, &turned)) } else { product(&scaled(base), &turned) };
        let at = math::add(math::turn(&rows, offset), p.vector(Attribute::POSITION, i));
        std::array::from_fn(|k| [rows[k][0], rows[k][1], rows[k][2], at[k]])
    }
}

fn dot([x, y, z]: Vec3, [a, b, c]: Vec3) -> f32 {
    (y * b + z * c) + x * a
}

/// The rows of a rotation that stands on the normal, with its z or its x along it (`2E93F0`).
fn stand(normal: Vec3, up: bool) -> [Vec3; 3] {
    let length = dot(normal, normal).sqrt();
    if length == 0.0 || !length.is_finite() {
        return math::IDENTITY_ROWS;
    }
    let n = math::unit(normal);
    let [x, y, z] = n;
    let side = math::unit([(1.0 - z) * (y * y) + z, 0.0, -x]);
    let side = math::unit(math::sub(side, math::scale(n, dot(side, n))));
    let third = math::cross(n, side);
    let [a, b, c] = if up { [third, math::scale(side, -1.0), n] } else { [n, side, third] };
    std::array::from_fn(|k| [a[k], b[k], c[k]])
}

fn product(a: &[Vec3; 3], b: &[Vec3; 3]) -> [Vec3; 3] {
    a.map(|r| std::array::from_fn(|k| r[2] * b[2][k] + r[1] * b[1][k] + r[0] * b[0][k]))
}

impl Models {
    fn total(&self) -> f32 {
        self.chances.iter().sum()
    }

    fn exists(&self, n: i32) -> bool {
        usize::try_from(n).is_ok_and(|n| self.settings.models.get(n).is_some_and(Option::is_some))
    }

    /// By chance, with the next number of the system (`2EE000`).
    fn draw_one(&self, cx: &mut StepCx) -> i32 {
        let total = self.total();
        if total <= 0.0 {
            return NONE;
        }
        let mut left = total * cx.random.query();
        let mut last = NONE;
        for (n, chance) in self.chances.iter().enumerate().filter(|(_, chance)| **chance > 0.0) {
            last = n as i32;
            left -= chance;
            if left <= 0.0 {
                break;
            }
        }
        last
    }

    /// Whether there is anything to draw at all.
    fn has_any(&self, cx: &DrawCx<'_>) -> bool {
        cx.has_model(self.settings.point) || self.total() > 0.0
    }

    /// In the engine's order: each may draw random numbers.
    fn whole(&self, cx: &mut DrawCx<'_>) -> Whole {
        let radius = self.place.radius.collection(cx);
        let alpha = self.color.alpha.collection(cx);
        Whole { radius, alpha, roll: self.place.roll.collection(cx), color: self.color.scale.collection(cx) }
    }

    /// Runs `f` with the inputs of each particle, evaluated in the engine's order (`2EB070`).
    fn each_own(&self, cx: &mut DrawCx<'_>, mut f: impl FnMut(&DrawCx<'_>, usize, Own)) {
        let count = cx.particles().len();
        let batches = (count / TOGETHER).max(1);
        for batch in 0..batches {
            cx.first = batch * TOGETHER;
            cx.last = if batch + 1 == batches { count } else { cx.first + TOGETHER };
            let place = &self.place;
            let [mut scale, mut offset, mut rotation] = [&place.scale, &place.offset, &place.rotation].map(|v| v.reader(cx));
            let [skin, rate] = [&self.skin, &self.animation.rate].map(|v| v.reader(cx));
            let manual = self.manual.as_ref().map(|v| v.reader(cx));
            let shown = self.shown.reader(cx);
            let own = cx.first..cx.last;
            // This one only draws.
            (cx.first, cx.last) = (0, 0);
            self.style_time.reader(cx);
            cx.last = usize::MAX;
            for i in own {
                let (rotation, scale, offset) = (rotation.at(cx, i), scale.at(cx, i), offset.at(cx, i));
                let own = Own {
                    rotation,
                    scale,
                    offset,
                    skin: skin.at(cx, i),
                    rate: rate.at(cx, i),
                    manual: manual.as_ref().map(|v| v.at(cx, i)),
                    shown: shown.at(cx, i) >= 1.0,
                };
                f(cx, i, own);
            }
        }
    }

    /// The model of a particle: the one chosen by hand if it is there, otherwise its own.
    fn chosen(&self, cx: &DrawCx<'_>, i: usize, own: &Own) -> i32 {
        let manual = own.manual.filter(|_| self.manual.as_ref().is_some_and(|v| v.literal().is_none()));
        manual.map(truncate).filter(|n| self.exists(*n)).unwrap_or(cx.particles().int(self.slot, i))
    }

    /// The number that says which parts show; -1 when nothing sets one.
    fn parts(&self, cx: &DrawCx<'_>, i: usize) -> [i32; 2] {
        let p = cx.particles();
        let [group, part] = self.parts;
        if self.settings.meshes == Meshes::Default || !(p.is_stored(group) || p.is_stored(part)) {
            return [-1; 2];
        }
        let part = if p.is_stored(part) && part != Attribute::UNUSED { p.float(part, i) } else { 1.0 };
        [truncate(p.float(group, i)), truncate(part)]
    }

    /// Whether the renderer has a turn among the others, and whether its models play sequences (`2E91F0`, `2E8BC0`). Fading
    /// changes neither: the game's `gameinfo.gi` sets `PET_SupportFadingOpaqueModels` (`B1170`).
    fn turn(&self, cx: &DrawCx<'_>) -> [bool; 2] {
        let s = &self.settings;
        let listed = || s.models.iter().flatten();
        let moves = s.point.is_some() || listed().any(|name| !cx.model_sequences(name).is_empty());
        let own = moves && !s.apart && (s.interleaved || listed().any(|name| cx.is_translucent(name)));
        let turn = own || s.always_in_turn;
        [turn, turn || s.animated && moves]
    }

    /// The number of the sequence the settings name, found in the first model of the list (`2EE262`).
    fn named(&self, cx: &DrawCx<'_>) -> Option<usize> {
        let sequences = cx.model_sequences(self.settings.models.first()?.as_deref()?);
        let ModelSettings { sequence, activity, .. } = &self.settings;
        if !sequence.is_empty() {
            return sequences.iter().position(|s| s.name.eq_ignore_ascii_case(sequence));
        }
        sequences.iter().position(|s| s.activities.iter().any(|a| a.eq_ignore_ascii_case(activity)))
    }

    /// Measures each model whose size was given, where it stands now.
    fn put(&self, kept: &mut Kept, cx: &mut DrawCx<'_>, whole: &Whole) {
        // Scene system `180040`: an animated one has the box of its sequence, by default the first.
        let [_, animated] = self.turn(cx);
        let named = self.named(cx);
        let boxes = &mut kept.boxes;
        let sizes: Vec<_> = self.settings.models.iter().map(|name| cx.model_box(name.as_deref()?)).collect();
        // Without a size there is no box, but the inputs draw all the same.
        boxes.clear();
        self.each_own(cx, |cx, i, input| {
            let p = cx.particles();
            let Some(n) = usize::try_from(self.chosen(cx, i, &input)).ok() else { return };
            let Some([mut min, mut max]) = sizes.get(n).copied().flatten() else { return };
            let from = if self.settings.center { math::scale(math::add(min, max), 0.5) } else { [0.0; 3] };
            let name = self.settings.models.get(n).and_then(Option::as_deref).filter(|_| animated);
            if let Some([first, ..]) = name.map(|name| cx.model_sequences(name)).filter(|s| !s.is_empty()) {
                let own = self.animation.sequence.and_then(|a| usize::try_from(truncate(p.float(a, i))).ok());
                let all = cx.model_sequences(name.unwrap_or_default());
                [min, max] = named.or(own).and_then(|k| all.get(k)).unwrap_or(first).corners;
            }
            let own = [math::sub(min, from), math::sub(max, from)];
            boxes.push((p.birth(i), turned_box(own, &self.place.of(cx, i, whole, &input))));
        });
    }

    /// Runs `f` on the model of each particle, with whether it is shown. The inputs draw the numbers of the last step again.
    fn each(&self, kept: &Kept, cx: &mut DrawCx<'_>, mut f: impl FnMut(&DrawCx<'_>, usize, ModelRecord, bool)) {
        let before = cx.random.go_to(kept.query);
        let whole = self.whole(cx);
        let time = *cx.time();
        self.each_own(cx, |cx, i, own| {
            let p = cx.particles();
            let float = |a| p.float(a, i);
            if p.int(self.slot, i) == NONE {
                return;
            }
            let a = &self.animation;
            let seconds = if a.from_endcap && time.in_endcap { time.endcap_age() } else { time.current - float(Attribute::CREATION_TIME) };
            let rate = own.rate * a.rate_scale.map_or(1.0, float);
            let [red, green, blue] = if self.color.suppressed {
                [255; 3]
            } else {
                let tint = p.vector(Attribute::TINT, i).map(|v| truncate(v * 255.0) as u8);
                tinted(tint, self.color.blend, whole.color)
            };
            let opacity = whole.alpha * (float(self.color.alpha2) * float(Attribute::ALPHA));
            let record = ModelRecord {
                model: self.chosen(cx, i, &own),
                transform: self.place.of(cx, i, &whole, &own),
                color: [red, green, blue, math::round(math::saturate(opacity) * 255.0) as u8],
                skin: truncate(own.skin),
                sequence: a.sequence.map_or(-1, |a| truncate(float(a))),
                time: a.frame.map_or(seconds, float),
                rate: if a.frame.is_some() { 1.0 } else { rate },
                meshes: self.parts(cx, i),
            };
            f(cx, i, record, own.shown);
        });
        cx.random.go_to(before);
    }

    fn variable(cx: &DrawCx<'_>, i: usize, (a, scale): (Attribute, f32)) -> [f32; 4] {
        let p = cx.particles();
        if a.kind() == AttributeKind::Vector {
            let [x, y, z] = math::scale(p.vector(a, i), scale);
            [x, y, z, 0.0]
        } else {
            [p.float(a, i) * scale; 4]
        }
    }
}

/// Round a box that was turned, in whole units as the scene keeps it (scene system `4C74B0`, `D8890`).
fn turned_box([min, max]: [Vec3; 2], rows: &[[f32; 4]; 3]) -> [Vec3; 2] {
    let middle = math::scale(math::add(max, min), 0.5);
    let half = math::sub(max, middle);
    let both = rows.map(|[x, y, z, at]| {
        let middle = ((x * middle[0] + y * middle[1]) + z * middle[2]) + at;
        let half = ((half[1] * y).abs() + (half[0] * x).abs()) + (half[2] * z).abs();
        [(middle - half).floor(), (middle + half).ceil()]
    });
    [both.map(|[low, _]| low), both.map(|[_, high]| high)]
}

impl Renderer for Models {
    type Batch = ModelBatch;
    type State = Kept;

    // `2E7860`
    fn access(&self) -> Access {
        let own = [
            Attribute::POSITION,
            Attribute::RADIUS,
            Attribute::ROTATION,
            Attribute::TINT,
            Attribute::ALPHA,
            Attribute::CREATION_TIME,
            Attribute::SEQUENCE,
            Attribute::YAW,
            Attribute::PITCH,
            Attribute::NORMAL,
            self.color.alpha2,
        ];
        let read = self.parts.into_iter().chain(self.animation.read).chain(self.variables.iter().map(|(a, _)| *a));
        let reads = own.into_iter().chain(read).fold(self.slot.set(), AttributeSet::with);
        Access { reads, writes: self.slot.set(), ..Access::default() }
    }

    fn settings(&self) -> ModelSettings {
        self.settings.clone()
    }

    fn created(&self, cx: &mut StepCx, new: Range<usize>) {
        let given = cx.has_model(self.settings.point);
        let manual = self.manual.as_ref().map(|v| v.reader_of_all(cx));
        for i in new {
            let model = if given {
                GIVEN
            } else {
                // The engine takes the values of the first particles for the new ones.
                let chosen = manual.as_ref().map(|v| truncate(v.at(cx, i))).filter(|n| self.exists(*n));
                chosen.unwrap_or_else(|| self.draw_one(cx))
            };
            cx.particles.set(self.slot, i, Cell::Int(model));
        }
    }

    // `2E9C30`, `2EB070`
    fn follow(&self, kept: &mut Kept, cx: &mut DrawCx<'_>, shown: bool, _most: usize) {
        // Those that are switched off stay where they were.
        kept.hidden = !(shown && cx.is_on_again() && self.has_any(cx));
        if !shown || cx.particles().is_empty() {
            return;
        }
        kept.query = cx.random.queries();
        let whole = self.whole(cx);
        if kept.hidden {
            return;
        }
        self.put(kept, cx, &whole);
    }

    // `49F60`
    fn measure(&self, kept: &Kept, particles: &Particles) -> Option<[Vec3; 2]> {
        let alive: BTreeSet<u64> = (0..particles.len()).map(|i| particles.birth(i)).collect();
        kept.boxes.iter().filter(|(born, _)| alive.contains(born)).map(|(_, b)| *b).reduce(math::around_both)
    }

    fn models(&self, kept: &Kept, cx: &mut DrawCx<'_>) -> Vec<(usize, ModelRecord)> {
        let mut all = Vec::new();
        self.each(kept, cx, |_, i, record, _| all.push((i, record)));
        all
    }

    fn draw(&self, kept: &Kept, cx: &mut DrawCx<'_>, out: &mut ModelBatch) {
        if kept.hidden || !self.has_any(cx) {
            return;
        }
        [out.in_turn, out.animated] = self.turn(cx);
        self.each(kept, cx, |cx, i, record, shown| {
            if shown {
                out.records.push(record);
                out.variables.extend(self.variables.iter().map(|v| Self::variable(cx, i, *v)));
            }
        });
    }
}
