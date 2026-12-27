// Draws all particles as one liquid.
use s2_particle_sim::draw::{BlobBatch, BlobSettings, DrawCx};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RenderBlobs", list: List::Renderers, engine: &[0x2E4720, 0x115F0, 0x12770], notes: &[], build };

struct Blobs {
    settings: BlobSettings,
    cube: FloatValue,
    cutoff: FloatValue,
    radius: FloatValue,
    /// Its place scales the three.
    scale_point: Option<usize>,
    variables: Vec<(Attribute, f32)>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let variables =
        b.objects("m_MaterialVars", |b| Ok((b.text_or("m_strVariable", String::new())?, b.attribute("m_nVariableField")?, b.float_or("m_flScale", 1.0)?)))?;
    // Room on the graphics card.
    b.ignore(&["m_nVertexCountKb", "m_nIndexCountKb"]);
    Ok(Built::renderer(Blobs {
        settings: BlobSettings { material: b.resource_or_none("m_hMaterial")?, variables: variables.iter().map(|(name, ..)| name.clone()).collect() },
        cube: b.float_input_or("m_cubeWidth", 1.0)?,
        cutoff: b.float_input_or("m_cutoffRadius", 3.3)?,
        radius: b.float_input_or("m_renderRadius", 1.3)?,
        scale_point: usize::try_from(b.int_or("m_nScaleCP", -1)?).ok().map(|p| p.min(63)),
        variables: variables.into_iter().map(|(_, field, scale)| (field, scale)).collect(),
    }))
}

impl Renderer for Blobs {
    type Batch = BlobBatch;
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.variables.iter().fold(Attribute::POSITION.set(), |all, v| all.with(v.0)), ..Access::default() }
    }

    fn settings(&self) -> BlobSettings {
        self.settings.clone()
    }

    // The strength is not used.
    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut BlobBatch) {
        let mut sizes = [&self.cube, &self.cutoff, &self.radius].map(|v| v.collection(cx));
        if let Some(p) = self.scale_point {
            sizes = math::mul(sizes, cx.points().get(p).position);
        }
        let [cube, cutoff, radius] = sizes;
        let radius = radius.min(cutoff * 0.999);
        let p = cx.particles();
        if self.settings.material.is_none() || p.is_empty() || !(cutoff >= 0.01 && radius >= 0.01) {
            return;
        }
        (out.cube, out.cutoff, out.radius) = (cube, cutoff, radius);
        out.points.extend((0..p.len()).map(|i| p.vector(Attribute::POSITION, i)));
        // Of the first particle.
        out.variables.extend(self.variables.iter().map(|&(a, scale)| {
            if a.kind() == AttributeKind::Vector {
                let [x, y, z] = math::scale(p.vector(a, 0), scale);
                [x, y, z, 0.0]
            } else {
                [p.float(a, 0) * scale; 4]
            }
        }));
    }
}
