// Puts control points on the models of the system's particles, one each, for children to go on with.
use std::sync::Arc;

use s2_particle_sim::model::Hold;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointsToModelParticles", list: List::Operators, engine: &[0x1E0EC0, 0x1E0DF0], notes: &[], build };

const POINTS: i32 = 64;

struct SetPoints {
    first: i32,
    number: i32,
    source: i32,
    hold: Arc<Hold>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let attached = b.bool("m_bAttachment")?;
    // Without a name, or a model to have it, the point stays where it is.
    let attachment = b.text("m_AttachmentName")?;
    let hold = Hold { attachment: attached.then_some(attachment), hitbox_set: b.text("m_HitboxSetName")?, bones: b.bool("m_bSkin")? };
    let points =
        SetPoints { first: b.int("m_nFirstControlPoint")?, number: b.int("m_nNumControlPoints")?, source: b.int("m_nFirstSourcePoint")?, hold: Arc::new(hold) };
    Ok(Built::operator(points))
}

impl SetPoints {
    /// Each point with its particle.
    fn pairs(&self, count: usize) -> impl Iterator<Item = (usize, i32)> {
        let first = self.first.clamp(0, POINTS - 1);
        let left = i32::try_from(count).unwrap_or(i32::MAX).saturating_sub(self.source);
        let source = self.source;
        (0..left.min(self.number).min(POINTS - first)).map(move |k| ((first + k) as usize, source.wrapping_add(k)))
    }
}

impl Operator for SetPoints {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::ID.set(), ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        for (point, i) in self.pairs(cx.particles.len()) {
            let i = usize::try_from(i).ok();
            if self.hold.attachment.is_none() {
                let position = i.map_or([0.0; 3], |i| cx.particles.vector(Attribute::POSITION, i));
                cx.place_point(point, position);
            }
            if let Some(i) = i {
                cx.hold_point(point, i, &self.hold);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(first: i32, number: i32, source: i32, count: usize) -> Vec<(usize, i32)> {
        SetPoints { first, number, source, hold: Arc::new(Hold { attachment: None, hitbox_set: String::new(), bones: false }) }.pairs(count).collect()
    }

    #[test]
    fn there_is_a_point_for_each_particle_that_is_left() {
        assert_eq!(pairs(10, 3, 0, 2), [(10, 0), (11, 1)]);
        assert_eq!(pairs(10, 2, 1, 9), [(10, 1), (11, 2)]);
        assert_eq!(pairs(10, 2, 5, 5), []);
    }

    #[test]
    fn the_points_end_at_64() {
        assert_eq!(pairs(62, 9, 0, 50), [(62, 0), (63, 1)]);
        assert_eq!(pairs(90, 9, 3, 50), [(63, 3)]);
        assert_eq!(pairs(-7, 1, 0, 50), [(0, 0)]);
    }

    #[test]
    fn none_or_fewer_are_none() {
        assert_eq!(pairs(1, 0, 0, 4), []);
        assert_eq!(pairs(1, -3, 0, 4), []);
        assert_eq!(pairs(1, 1, 0, 0), []);
    }
}
