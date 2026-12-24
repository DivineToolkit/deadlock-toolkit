// Draws a tube through the particles.
use s2_particle_sim::draw::{scaled, tinted, CableBatch, CableParams, CableSettings, DrawCx, StripPoint, StripRecord};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RenderCables",
    list: List::Renderers,
    engine: &[0xC48D0, 0xC5700, 0xC7240, 0xC7570, 0xC7910, 0xC8620, 0xC3DB0, 0xC4E00],
    notes: &[],
    build,
};

struct Cables {
    settings: CableSettings,
    radius: FloatValue,
    alpha: FloatValue,
    color: VectorValue,
    blend: i64,
    caps: Option<Caps>,
    /// Whether the repeats are for the whole cable.
    by_path: bool,
    /// Along and round.
    repeats: [FloatValue; 2],
    /// Round and along, of the colour and then of the normal map.
    offsets: [FloatValue; 4],
    light: Option<TransformValue>,
    floats: Vec<FloatValue>,
    vectors: Vec<VectorValue>,
}

#[derive(Clone, Copy)]
struct Caps {
    roundness: f32,
    offset: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.expect_false("m_bOnlyRenderInEffectsBloomPass")?;
    let (names, floats) =
        b.objects("m_MaterialFloatVars", |b| Ok((b.text_or("m_strVariable", String::new())?, b.float_input("m_flInput")?)))?.into_iter().unzip();
    let (vector_names, vectors) =
        b.objects("m_MaterialVecVars", |b| Ok((b.text_or("m_strVariable", String::new())?, b.vector_input("m_vecInput")?)))?.into_iter().unzip();
    let sides = 4 * (b.int("m_nRoundness")?.clamp(0, 3) as u32 + 1);
    let settings = CableSettings {
        material: b.resource("m_hMaterial")?,
        steps: [b.int("m_nMinTesselation")?, b.int("m_nMaxTesselation")?].map(|n| n.clamp(1, 128)),
        step_scale: b.float("m_flTessScale")?,
        sides: b.bool_or("m_nForceRoundnessFixed", false)?.then_some(sides),
        floats: names,
        vectors: vector_names,
    };
    let caps = Caps { roundness: b.float("m_flCapRoundness")?.clamp(0.0, 2.0), offset: b.float("m_flCapOffsetAmount")?.clamp(0.01, 2.0) };
    Ok(Built::renderer(Cables {
        settings,
        radius: b.float_input("m_flRadiusScale")?,
        alpha: b.float_input("m_flAlphaScale")?,
        color: b.vector_input("m_vecColorScale")?,
        blend: b.choice("m_nColorBlendType")?,
        caps: b.bool_or("m_bDrawCableCaps", false)?.then_some(caps),
        by_path: b.choice("m_nTextureRepetitionMode")? == 1,
        repeats: [b.float_input("m_flTextureRepeatsPerSegment")?, b.float_input("m_flTextureRepeatsCircumference")?],
        offsets: [
            b.float_input_or("m_flColorMapOffsetU", 0.0)?,
            b.float_input_or("m_flColorMapOffsetV", 0.0)?,
            b.float_input_or("m_flNormalMapOffsetU", 0.0)?,
            b.float_input_or("m_flNormalMapOffsetV", 0.0)?,
        ],
        light: if b.transform_is_set("m_LightingTransform")? { Some(b.transform("m_LightingTransform")?) } else { None },
        floats,
        vectors,
    }))
}

fn dot([x, y, z]: Vec3, [a, b, c]: Vec3) -> f32 {
    (z * c + y * b) + x * a
}

/// Length 1 but for a trace, which leaves none at none (`C4E00`).
fn direction(v: Vec3, reciprocal: Reciprocal) -> Vec3 {
    math::scale(v, reciprocal.refined_root(dot(v, v) + f32::EPSILON))
}

/// Any direction across `n`, the same one each time (`367020`).
fn across(n: Vec3) -> Vec3 {
    if n == [0.0; 3] {
        return [0.0, 0.0, 1.0];
    }
    let [x, y, z] = n;
    let side = math::unit([(1.0 - z) * (y * y) + z, 0.0, -x]);
    math::unit(math::sub(side, math::scale(n, dot(side, n))))
}

/// `side`, which was across `before`, turned as little as it takes to be across `now`.
fn carried(side: Vec3, before: Vec3, now: Vec3, reciprocal: Reciprocal) -> Vec3 {
    if now == [0.0; 3] {
        return side;
    }
    let cos = dot(now, before).clamp(-1.0, 1.0);
    let axis = math::cross(before, now);
    let sin = dot(axis, axis).sqrt();
    let turned = if cos.abs() <= 0.999 && sin != 0.0 {
        let axis = math::scale(axis, 1.0 / sin);
        let along = math::scale(axis, dot(axis, side) * (1.0 - cos));
        math::add(math::add(math::scale(math::cross(axis, side), sin), math::scale(side, cos)), along)
    } else {
        side
    };
    direction(math::sub(turned, math::scale(now, dot(now, turned))), reciprocal)
}

/// A value of the first particle's, for all.
fn first(v: &FloatValue, cx: &mut DrawCx<'_>) -> f32 {
    v.reader(cx).at(cx, 0)
}

fn first_vector(v: &VectorValue, cx: &mut DrawCx<'_>) -> Vec3 {
    v.reader(cx).at(cx, 0)
}

/// Without its whole part.
fn fraction(v: f32) -> f32 {
    v - truncate(v) as f32
}

impl Caps {
    /// The four points of the cap at `end`, from the cable outwards; `out` is the way there (`C7240`, `C7570`).
    fn points(self, end: Vec3, out: Vec3, radius: f32) -> [StripPoint; 4] {
        let at = |along: f32, radius| StripPoint { position: math::add(end, math::scale(out, along)), radius };
        let far = radius * self.offset;
        [at(-(far * self.roundness * 2.0), 0.0), at(0.0, radius), at(far, 0.0), at(0.01, -radius * self.roundness * 3.0)]
    }
}

impl Renderer for Cables {
    type Batch = CableBatch;
    type State = ();

    fn access(&self) -> Access {
        let reads = [Attribute::RADIUS, Attribute::TINT, Attribute::ALPHA].into_iter().fold(Attribute::POSITION.set(), AttributeSet::with);
        Access { reads, keep_order: true, ..Access::default() }
    }

    fn settings(&self) -> CableSettings {
        self.settings.clone()
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut CableBatch) {
        let count = cx.particles().len();
        if count < 2 {
            return;
        }
        let (alpha, radius) = (first(&self.alpha, cx), first(&self.radius, cx));
        if alpha == 0.0 || radius == 0.0 {
            return;
        }
        let scale = first_vector(&self.color, cx);
        let [along, round] = self.repeats.each_ref().map(|v| first(v, cx));
        let parts = if self.caps.is_some() { count + 1 } else { count - 1 };
        let [color_u, color_v, normal_u, normal_v] = self.offsets.each_ref().map(|v| fraction(first(v, cx)));
        out.params = CableParams {
            repeats: [round, if self.by_path { along / parts as f32 } else { along }],
            color_offset: [color_u, color_v],
            normal_offset: [normal_u, normal_v],
        };
        out.light = self.light.as_ref().map(|t| t.at(cx.points(), cx.time(), cx.time().current).position);
        out.floats.extend(self.floats.iter().map(|v| first(v, cx)));
        out.vectors.extend(self.vectors.iter().map(|v| first_vector(v, cx)));

        let (p, last, reciprocal) = (cx.particles(), count - 1, cx.reciprocal);
        let place = |i| p.vector(Attribute::POSITION, i);
        let size = |i| radius * p.float(Attribute::RADIUS, i);
        // As with ropes the scale of the alpha counts twice.
        let color = |i| {
            let own = p.vector(Attribute::TINT, i).map(|v| truncate(v * 255.0) as u8);
            let [r, g, b] = tinted(own, self.blend, scale);
            let opacity = (alpha * 255.0 * p.float(Attribute::ALPHA, i)).clamp(0.0, 255.0);
            [r, g, b, scaled(truncate(opacity) as u8, alpha)]
        };
        let way = |i| direction(math::sub(place(i + 1), place(i)), reciprocal);
        let mut side = across(way(0));
        if let Some(caps) = self.caps {
            let mut points = caps.points(place(0), math::scale(way(0), -1.0), size(0));
            points.reverse();
            out.records.push(StripRecord { v: [0.0, 1.0], colors: [color(0); 2], points, normals: [side; 2], ..StripRecord::default() });
        }
        for i in 0..last {
            // The last particle has the side of the one before.
            let next = if i + 1 < last { carried(side, way(i), way(i + 1), reciprocal) } else { side };
            let at = [i.saturating_sub(1), i, i + 1, (i + 2).min(last)];
            // The engine's segments take their second colour from the next one, and the last has none to take.
            let end = if i + 1 == last && self.caps.is_none() { i } else { i + 1 };
            // Not moved on by a cap: the engine lays the first one over the first segment's part of the texture.
            let v = i as f32;
            out.records.push(StripRecord {
                v: [v, v + 1.0],
                colors: [color(i), color(end)],
                points: at.map(|i| StripPoint { position: place(i), radius: size(i).max(0.0) }),
                normals: [side, next],
                ..StripRecord::default()
            });
            side = next;
        }
        if let Some(caps) = self.caps {
            let (v, points) = (count as f32, caps.points(place(last), way(last - 1), size(last)));
            out.records.push(StripRecord { v: [v, v + 1.0], colors: [color(last); 2], points, normals: [side; 2], ..StripRecord::default() });
        }
    }
}
