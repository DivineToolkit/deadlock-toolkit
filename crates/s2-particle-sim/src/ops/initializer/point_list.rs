// Puts new particles on the points of a list, or evenly along the line through them.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_PointList", list: List::Initializers, engine: &[0x164E70, 0xA3630], notes: &[], build };

struct Place {
    control_point: usize,
    local: bool,
    offset: Vec3,
}

struct PointList {
    field: Attribute,
    places: Vec<Place>,
    along: bool,
    closed: bool,
    /// How many particles take the whole line, both ends included.
    per_line: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    let places = b.objects("m_pointList", |o| {
        Ok(Place {
            control_point: o.int_or("m_nControlPoint", 0)?.clamp(0, 63) as usize,
            local: o.bool_or("m_bLocalCoords", false)?,
            offset: o.vector_or("m_vOffset", [0.0; 3])?,
        })
    })?;
    let along = b.bool("m_bPlaceAlongPath")?;
    let closed = b.bool("m_bClosedLoop")?;
    let per_line = b.int("m_nNumPointsAlongPath")?;
    Ok(Built::initializer(PointList { field, places, along, closed, per_line }))
}

impl Place {
    fn at(&self, cx: &StepCx) -> Vec3 {
        let point = cx.points.get(self.control_point);
        let o = self.offset;
        let offset = if self.local { std::array::from_fn(|k| (o[1] * point.left[k] + o[0] * point.forward[k]) + o[2] * point.up[k]) } else { o };
        math::add(point.position, offset)
    }
}

fn length([x, y, z]: Vec3) -> f32 {
    ((z * z + y * y) + x * x).sqrt()
}

/// How far along the line a particle is.
fn way(i: usize, per_line: i32, total: f32) -> f32 {
    let turn = (i as i32).checked_rem(per_line).unwrap_or(0);
    ((1.0 / per_line.wrapping_sub(1) as f32) * turn as f32) * total
}

/// The place `way` along the line and the number of its leg's end. A way past the end has none.
fn on_line(line: &[Vec3], way: f32) -> Option<(usize, Vec3)> {
    let mut before = 0.0;
    for (k, pair) in line.windows(2).enumerate() {
        let &[from, to] = pair else { continue };
        let leg = math::sub(to, from);
        let after = length(leg) + before;
        if after >= way {
            let part = if before == after { f32::from(way - after >= 0.0) } else { ((way - before) / (after - before)).clamp(0.0, 1.0) };
            return Some((k + 1, math::add(math::scale(leg, part), from)));
        }
        before = after;
    }
    None
}

impl Initializer for PointList {
    type State = ();

    fn access(&self) -> Access {
        let mut writes = self.field.set();
        if self.field == Attribute::POSITION {
            writes |= Attribute::PREVIOUS_POSITION.set();
        }
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), writes, ..Access::default() }
    }

    fn stays_whole(&self) -> bool {
        true
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut line: Vec<Vec3> = self.places.iter().map(|p| p.at(cx)).collect();
        let Some(&first) = line.first() else { return };
        let position = self.field == Attribute::POSITION;
        if !self.along || line.len() < 2 {
            for i in new {
                let at = line[i % line.len()];
                cx.particles.set_vector(self.field, i, at);
                if position {
                    cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, at);
                }
            }
            return;
        }
        if self.closed {
            line.push(first);
        }
        let total = line.windows(2).fold(0.0, |sum, pair| sum + length(math::sub(pair[1], pair[0])));
        for i in new {
            let Some((leg, at)) = on_line(&line, way(i, self.per_line, total)) else { continue };
            cx.particles.set_vector(self.field, i, at);
            // As in the engine, the particle with the number of the leg gets it, not this one.
            if position && leg < cx.particles.capacity() {
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, leg, at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: [Vec3; 3] = [[0.0; 3], [10.0, 0.0, 0.0], [10.0, 30.0, 0.0]];

    #[test]
    fn the_line_is_shared_out_by_length() {
        let places: Vec<_> = (0..6).map(|i| on_line(&LINE, way(i, 5, 40.0))).collect();
        assert_eq!(places[0], Some((1, [0.0; 3])));
        assert_eq!(places[1], Some((1, [10.0, 0.0, 0.0])));
        assert_eq!(places[2], Some((2, [10.0, 10.0, 0.0])));
        assert_eq!(places[4], Some((2, [10.0, 30.0, 0.0])));
        assert_eq!(places[5], places[0]);
    }

    #[test]
    fn a_way_past_the_end_and_one_that_is_no_number_have_no_place() {
        assert_eq!(on_line(&LINE, 40.1), None);
        assert_eq!(on_line(&LINE, way(0, 1, 40.0)), None);
    }

    // 16518A: with no way between two points it is the second.
    #[test]
    fn a_leg_of_no_length_ends_at_once() {
        assert_eq!(on_line(&[[1.0; 3], [1.0; 3]], 0.0), Some((1, [1.0; 3])));
    }
}
