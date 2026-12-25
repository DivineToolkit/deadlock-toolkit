// Lets new particles live as long as the sequence of the sheet they show.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_SequenceLifeTime", list: List::Initializers, engine: &[0x14E320, 0x2CA910], notes: &[], build };

struct SequenceLife {
    rate: f32,
    /// What the renderers draw with, in their order.
    textures: Vec<String>,
}

/// The time of each sequence once it is known, empty when no renderer has a sheet.
#[derive(Clone, Default)]
struct Asked(Option<Vec<f32>>);

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let textures = b.definition().sheet_textures.clone();
    Ok(Built::initializer(SequenceLife { rate: b.float("m_flFramerate")?, textures }))
}

impl SequenceLife {
    /// The first renderer with a sheet counts. `None` while one before it is not known.
    fn times(&self, cx: &mut StepCx) -> Option<Vec<f32>> {
        for texture in &self.textures {
            let times = cx.sequence_times(texture)?;
            if !times.is_empty() {
                return Some(times);
            }
        }
        Some(Vec::new())
    }

    /// A sequence that is not there, or takes no time, counts as one second at any rate.
    fn life(&self, times: &[f32], sequence: f32) -> f32 {
        let time = usize::try_from(truncate(sequence)).ok().and_then(|n| times.get(n)).copied().unwrap_or(0.0);
        if time == 0.0 {
            1.0
        } else {
            time / self.rate
        }
    }
}

impl Initializer for SequenceLife {
    type State = Asked;

    fn access(&self) -> Access {
        Access { reads: Attribute::SEQUENCE.set(), writes: Attribute::LIFETIME.set(), ..Access::default() }
    }

    fn create(&self, _: &mut Random) -> Asked {
        Asked::default()
    }

    fn run(&self, asked: &mut Asked, cx: &mut StepCx, new: Range<usize>) {
        if self.rate == 0.0 {
            return;
        }
        if asked.0.is_none() {
            asked.0 = self.times(cx);
        }
        let Some(times) = asked.0.as_ref().filter(|t| !t.is_empty()) else { return };
        for i in new {
            let life = self.life(times, cx.particles.float(Attribute::SEQUENCE, i));
            cx.particles.set_float(Attribute::LIFETIME, i, life);
        }
    }
}
