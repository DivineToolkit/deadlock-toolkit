// Each particle lays a material on the surfaces inside its box.
use s2_particle_sim::draw::{scaled, tinted, DrawCx, ProjectedBatch, ProjectedRecord, ProjectedSettings};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Particles;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RenderProjected", list: List::Renderers, engine: &[0x2F2B50, 0x2F27F0, 0x0A0720, 0x31BF90, 0x365C90], notes: &[], build };

struct Projected {
    settings: ProjectedSettings,
    material: FloatValue,
    radius: FloatValue,
    alpha: FloatValue,
    roll: FloatValue,
    color: VectorValue,
    blend: i64,
    alpha2: Attribute,
    to_normal: bool,
    /// The box's length along the normal; without it twice the radius.
    depth: Option<f32>,
    variables: Vec<(Attribute, f32)>,
}

// The defaults are those of the constructor, `31BF90`.
fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let materials = b.objects("m_vecProjectedMaterials", |b| b.resource("m_hMaterial"))?;
    let variables =
        b.objects("m_MaterialVars", |b| Ok((b.text_or("m_strVariable", String::new())?, b.attribute("m_nVariableField")?, b.float_or("m_flScale", 1.0)?)))?;
    let range = [b.float_or("m_flMinProjectionDepth", -128.0)?, b.float_or("m_flMaxProjectionDepth", 128.0)?];
    let depth = b.bool_or("m_bEnableProjectedDepthControls", false)?.then_some(range[1] - range[0]);
    // The scene keeps what it may fall on, and nothing was found that reads it.
    b.expect_false("m_bProjectCharacter")?;
    let world = b.bool_or("m_bProjectWorld", true)?;
    b.expect("m_bProjectWorld", world);
    // Nor was a reader of this found; the game's files only ever turn it off.
    b.ignore(&["m_bProjectWater"]);
    b.ignore(&["m_bCannotBeRefracted"]);
    // No code of the class reads them.
    b.ignore(&["VisibilityInputs"]);
    Ok(Built::renderer(Projected {
        settings: ProjectedSettings {
            materials,
            flip: b.bool_or("m_bFlipHorizontal", false)?,
            animation_rate: b.float_or("m_flAnimationTimeScale", 1.0)?,
            variables: variables.iter().map(|(name, ..)| name.clone()).collect(),
        },
        material: b.float_input_or("m_flMaterialSelection", 0.0)?,
        radius: b.float_input_or("m_flRadiusScale", 1.0)?,
        alpha: b.float_input_or("m_flAlphaScale", 1.0)?,
        roll: b.float_input_or("m_flRollScale", 1.0)?,
        color: b.vector_input_or("m_vecColorScale", [1.0; 3])?,
        blend: b.choice_or("m_nColorBlendType", 0)?,
        alpha2: b.attribute_or("m_nAlpha2Field", Attribute::ALPHA2)?,
        to_normal: b.bool_or("m_bOrientToNormal", false)?,
        depth,
        variables: variables.into_iter().map(|(_, field, scale)| (field, scale)).collect(),
    }))
}

impl Projected {
    /// Where the material looks: down on the ground, or against the normal.
    fn angles(&self, cx: &DrawCx<'_>, i: usize) -> Vec3 {
        if !self.to_normal {
            return [0.0, -180.0, 0.0];
        }
        let n = cx.particles().vector(Attribute::NORMAL, i);
        let aside = if n[2] * 0.0 + n[1] + n[0] * 0.0 > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        math::angles_of_axes(math::unit(math::cross(aside, n)), n, cx.reciprocal)
    }
}

// The client turns the box about its own z and stretches it (client 195F2A0).
fn transform(angles: Vec3, roll: f32, size: Vec3, at: Vec3) -> [[f32; 4]; 3] {
    let (base, spin) = (math::rows_of_angles(angles), math::rows_of_angles([0.0, roll.to_degrees(), 0.0]));
    std::array::from_fn(|r| {
        let axis = |c: usize| (base[r][0] * spin[0][c] + base[r][1] * spin[1][c] + base[r][2] * spin[2][c]) * size[c];
        [axis(0), axis(1), axis(2), at[r]]
    })
}

fn variable(p: &Particles, i: usize, (a, scale): (Attribute, f32)) -> [f32; 4] {
    if a.kind() == AttributeKind::Vector {
        let [x, y, z] = p.vector(a, i).map(|v| v * scale);
        [x, y, z, 0.0]
    } else {
        [scale * p.float(a, i); 4]
    }
}

impl Renderer for Projected {
    type Batch = ProjectedBatch;
    type State = ();

    // `2F27F0`
    fn access(&self) -> Access {
        let own = [
            Attribute::POSITION,
            Attribute::RADIUS,
            Attribute::ROTATION,
            Attribute::TINT,
            Attribute::ALPHA,
            Attribute::SEQUENCE,
            Attribute::ID,
            Attribute::SEQUENCE1,
            Attribute::NORMAL,
        ];
        let reads = own.into_iter().chain(self.variables.iter().map(|v| v.0)).fold(self.alpha2.set(), AttributeSet::with);
        Access { reads, keep_order: !self.variables.is_empty(), ..Access::default() }
    }

    fn settings(&self) -> ProjectedSettings {
        self.settings.clone()
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut ProjectedBatch) {
        let [radius, alpha, roll] = [&self.radius, &self.alpha, &self.roll].map(|v| v.collection(cx));
        let color = self.color.collection(cx);
        let material = self.material.reader(cx);
        let cx = &*cx;
        let p = cx.particles();
        let Some(last) = self.settings.materials.len().checked_sub(1) else { return };
        for i in 0..p.len() {
            let material = truncate(material.at(cx, i)).clamp(0, last as i32);
            let radius = radius * p.float(Attribute::RADIUS, i);
            if self.settings.materials[material as usize].is_none() || radius <= 0.0 || radius.is_nan() {
                continue;
            }
            let [r, g, b] = tinted(p.vector(Attribute::TINT, i).map(byte), self.blend, color);
            let strength = byte(p.float(self.alpha2, i) * p.float(Attribute::ALPHA, i));
            let size = [radius + radius, radius + radius, self.depth.unwrap_or(radius + radius)];
            out.records.push(ProjectedRecord {
                transform: transform(self.angles(cx, i), -(roll * p.float(Attribute::ROTATION, i)), size, p.vector(Attribute::POSITION, i)),
                color: [r, g, b, scaled(strength, alpha)],
                material,
                sequence: truncate(p.float(Attribute::SEQUENCE, i)) as f32,
                sequence1: p.float(Attribute::SEQUENCE1, i),
            });
            out.variables.extend(self.variables.iter().map(|v| variable(p, i, *v)));
        }
    }
}

// Not rounded, and what is outside 0 to 1 wraps.
fn byte(v: f32) -> u8 {
    truncate(v * 255.0) as u8
}
