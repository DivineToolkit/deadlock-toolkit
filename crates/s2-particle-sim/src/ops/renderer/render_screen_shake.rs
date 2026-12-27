// Every particle shakes the screen once.
use s2_particle_sim::draw::{DrawCx, ShakeBatch, ShakeRecord, ShakeSettings};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Particles;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RenderScreenShake", list: List::Renderers, engine: &[0x2FF2C0, 0x2F2570, 0x2FF1C0, 0x2FF200, 0x1CE330], notes: &[], build };

struct Shake {
    duration: (Attribute, f32),
    radius: (Attribute, f32),
    frequency: (Attribute, f32),
    amplitude: (Attribute, f32),
    only_at: Option<usize>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut scaled = |field: &str, scale| {
        let a = b.attribute(field)?;
        if a.kind() != AttributeKind::Float {
            return Err(BuildError(Reason::Field { field: format!("{field} = {a}") }));
        }
        Ok((a, b.float(scale)?))
    };
    let duration = scaled("m_nDurationField", "m_flDurationScale")?;
    let radius = scaled("m_nRadiusField", "m_flRadiusScale")?;
    let frequency = scaled("m_nFrequencyField", "m_flFrequencyScale")?;
    let amplitude = scaled("m_nAmplitudeField", "m_flAmplitudeScale")?;
    let only_at = usize::try_from(b.int("m_nFilterCP")?).ok();
    Ok(Built::renderer(Shake { duration, radius, frequency, amplitude, only_at }))
}

#[derive(Debug, Clone, Default)]
struct Shaken {
    /// Whether a frame was drawn since the last step: only then a step shakes. A system without particles is not (`42630`).
    drawn: bool,
    /// The particles that have just shaken.
    marked: Vec<usize>,
    started: Vec<ShakeRecord>,
}

impl Renderer for Shake {
    type Batch = ShakeBatch;
    type State = Shaken;

    fn access(&self) -> Access {
        let fields = [self.duration.0, self.radius.0, self.frequency.0, self.amplitude.0, Attribute::POSITION];
        let mark = Attribute::SCRATCH_FLOAT.set();
        Access { reads: fields.into_iter().fold(mark, AttributeSet::with), writes: mark, ..Access::default() }
    }

    fn settings(&self) -> ShakeSettings {
        ShakeSettings { only_at: self.only_at }
    }

    fn remember(&self, state: &mut Shaken, cx: &mut DrawCx<'_>) {
        state.drawn |= !cx.particles().is_empty();
    }

    fn follow(&self, state: &mut Shaken, cx: &mut DrawCx<'_>, shown: bool, _: usize) {
        if !shown || !std::mem::take(&mut state.drawn) {
            return;
        }
        state.started.clear();
        let p = cx.particles();
        for i in 0..p.len() {
            // The mark of one that has shaken. The game's files also keep the amplitude there.
            if p.float(Attribute::SCRATCH_FLOAT, i) == 1.0 {
                continue;
            }
            let [amplitude, frequency, duration, radius] = [self.amplitude, self.frequency, self.duration, self.radius].map(|(a, scale)| p.float(a, i) * scale);
            // One that is too weak yet is asked again.
            if amplitude == 0.0 || frequency == 0.0 || radius == 0.0 {
                continue;
            }
            state.marked.push(i);
            state.started.push(ShakeRecord { particle: p.birth(i), position: p.vector(Attribute::POSITION, i), amplitude, frequency, duration, radius });
        }
    }

    fn mark(&self, state: &mut Shaken, particles: &mut Particles) {
        for i in state.marked.drain(..) {
            particles.set_float(Attribute::SCRATCH_FLOAT, i, 1.0);
        }
    }

    fn draw(&self, state: &Shaken, _: &mut DrawCx<'_>, out: &mut ShakeBatch) {
        out.records.extend_from_slice(&state.started);
    }
}
