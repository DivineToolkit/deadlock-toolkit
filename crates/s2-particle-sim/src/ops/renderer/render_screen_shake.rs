// Every particle shakes the screen once.
use std::collections::HashSet;

use s2_particle_sim::draw::{DrawCx, ShakeBatch, ShakeRecord, ShakeSettings};
use s2_particle_sim::op::prelude::*;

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

/// The engine marks a particle that has shaken in its scratch attribute.
#[derive(Debug, Clone, Default)]
struct Shaken {
    /// Whether a frame was drawn since the last step: only then a step shakes.
    drawn: bool,
    shaken: HashSet<u64>,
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

    fn remember(&self, state: &mut Shaken, _: &mut DrawCx<'_>) {
        state.drawn = true;
    }

    fn follow(&self, state: &mut Shaken, cx: &mut DrawCx<'_>, shown: bool, _: usize) {
        if !shown || !std::mem::take(&mut state.drawn) {
            return;
        }
        state.started.clear();
        let p = cx.particles();
        let alive: HashSet<u64> = (0..p.len()).map(|i| p.birth(i)).collect();
        state.shaken.retain(|birth| alive.contains(birth));
        for i in 0..p.len() {
            let particle = p.birth(i);
            if state.shaken.contains(&particle) {
                continue;
            }
            let [amplitude, frequency, duration, radius] = [self.amplitude, self.frequency, self.duration, self.radius].map(|(a, scale)| p.float(a, i) * scale);
            // One that is too weak yet is asked again.
            if amplitude == 0.0 || frequency == 0.0 || radius == 0.0 {
                continue;
            }
            state.shaken.insert(particle);
            state.started.push(ShakeRecord { particle, position: p.vector(Attribute::POSITION, i), amplitude, frequency, duration, radius });
        }
    }

    fn draw(&self, state: &Shaken, _: &mut DrawCx<'_>, out: &mut ShakeBatch) {
        out.records.extend_from_slice(&state.started);
    }
}
