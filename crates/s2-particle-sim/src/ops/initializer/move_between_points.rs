// Sends new particles from where they are to a control point, and gives them the life the way takes.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_MoveBetweenPoints", list: List::Initializers, engine: &[0x14_C290], notes: &[], build };

struct Move {
    speed_min: FloatValue,
    speed_max: FloatValue,
    spread: FloatValue,
    start_offset: FloatValue,
    end_offset: FloatValue,
    end_point: usize,
    trail_bias: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::initializer(Move {
        speed_min: b.float_input("m_flSpeedMin")?,
        speed_max: b.float_input("m_flSpeedMax")?,
        spread: b.float_input("m_flEndSpread")?,
        start_offset: b.float_input("m_flStartOffset")?,
        end_offset: b.float_input("m_flEndOffset")?,
        end_point: usize::try_from(b.int("m_nEndControlPointNumber")?).unwrap_or(0),
        trail_bias: b.bool("m_bTrailBias")?,
    }))
}

fn length(v: Vec3) -> f32 {
    ((v[2] * v[2] + v[1] * v[1]) + v[0] * v[0]).sqrt()
}

/// The start and the end after the offsets along the way, and the way between them. The end moves first.
fn shortened(start: Vec3, end: Vec3, start_offset: f32, end_offset: f32) -> (Vec3, Vec3) {
    let (mut start, mut end) = (start, end);
    let mut way = math::sub(end, start);
    if end_offset != 0.0 {
        let part = end_offset / (length(way) + f32::EPSILON);
        end = math::add(end, math::scale(way, part));
        way = math::sub(end, start);
    }
    if start_offset != 0.0 {
        let part = start_offset / (length(way) + f32::EPSILON);
        start = math::add(start, math::scale(way, part));
        way = math::sub(end, start);
    }
    (start, way)
}

impl Initializer for Move {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::LIFETIME.set();
        let mut reads = Attribute::POSITION.set() | Attribute::CREATION_TIME.set();
        if self.trail_bias {
            reads |= Attribute::TRAIL_LENGTH.set();
        }
        Access { reads, writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let speed_min = self.speed_min.reader(cx);
        let speed_max = self.speed_max.reader(cx);
        let spread = self.spread.reader(cx);
        let start_offset = self.start_offset.reader(cx);
        let end_offset = self.end_offset.reader(cx);
        for i in new {
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let mut end = cx.points.born_at_frame(self.end_point, &cx.time, born).position;
            let spread = spread.at(cx, i);
            if spread > 0.0 {
                let draws = [cx.random.query(), cx.random.query(), cx.random.query()];
                end = math::add(end, math::scale(math::ball(draws).0, spread));
            }
            let from = cx.particles.vector(Attribute::POSITION, i);
            let offset = start_offset.at(cx, i);
            let (start, way) = shortened(from, end, offset, end_offset.at(cx, i));
            let least = speed_min.at(cx, i);
            let speed = (speed_max.at(cx, i) - least) * cx.random.query() + least;
            let far = length(way);
            let mut life = far / (speed + f32::EPSILON);
            if self.trail_bias {
                life += cx.particles.float(Attribute::TRAIL_LENGTH, i);
            }
            cx.particles.set(Attribute::LIFETIME, i, Cell::Float(life));
            let per = speed / (far + f32::EPSILON);
            let step = way.map(|c| (c * per) * cx.time.previous_dt);
            if offset != 0.0 {
                cx.particles.set_vector(Attribute::POSITION, i, start);
            }
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(start, step));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_offsets_the_way_is_the_whole_way() {
        assert_eq!(shortened([1.0, 1.0, 1.0], [4.0, 5.0, 1.0], 0.0, 0.0), ([1.0; 3], [3.0, 4.0, 0.0]));
    }

    // 14C8B6 to 14C9D3: the end moves along the way first, then the start along what is left.
    #[test]
    fn the_offsets_move_both_ends_along_the_way() {
        let (start, way) = shortened([0.0; 3], [10.0, 0.0, 0.0], 3.0, -5.0);
        assert!((start[0] - 3.0).abs() < 1e-5 && (way[0] - 2.0).abs() < 1e-5, "{start:?} {way:?}");
    }

    #[test]
    fn no_way_stays_none() {
        assert_eq!(shortened([2.0; 3], [2.0; 3], 4.0, 4.0), ([2.0; 3], [0.0; 3]));
    }
}
