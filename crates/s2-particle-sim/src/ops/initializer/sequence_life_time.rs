// Lets new particles live as long as the sequence of the sheet they show.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_SequenceLifeTime", list: List::Initializers, engine: &[0x14E320, 0x2CA910], notes: &[], build };

struct SequenceLife {
    rate: f32,
    /// What the renderers draw with, in their order.
    textures: Vec<String>,
}

/// The time of each sequence, once asked for; `None` when no renderer has a sheet.
#[derive(Clone, Default)]
struct Asked(Option<Option<Vec<f32>>>);

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let textures = b.definition().sheet_textures.clone();
    Ok(Built::initializer(SequenceLife { rate: b.float("m_flFramerate")?, textures }))
}

impl SequenceLife {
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
        // The first renderer with a sheet counts.
        let times = asked.0.get_or_insert_with(|| self.textures.iter().find_map(|t| cx.sequence_times(t)));
        let Some(times) = times else { return };
        for i in new {
            let life = self.life(times, cx.particles.float(Attribute::SEQUENCE, i));
            cx.particles.set_float(Attribute::LIFETIME, i, life);
        }
    }
}
