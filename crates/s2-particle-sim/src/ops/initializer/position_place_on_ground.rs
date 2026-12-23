// Puts new particles on the ground they find along a direction.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_PositionPlaceOnGround", list: List::Initializers, engine: &[0x13C680], notes: &[], build };

struct PlaceOnGround {
    offset: FloatValue,
    length: FloatValue,
    direction: VectorValue,
    ray: Ray,
    miss: i64,
    attribute: Attribute,
    previous_only: bool,
    normal: Option<Attribute>,
    by_radius: f32,
    preserve: Option<usize>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // Only heeded with a setting the game leaves out (`13D1D4`).
    b.ignore(&["m_bOffsetonColOnly"]);
    let water = if b.bool("m_bIncludeWater")? { WATER } else { 0 };
    let ignore = b.int("m_nIgnoreCP")?;
    let normal = if b.bool("m_bSetNormal")? { Some(b.attribute("m_nGroundNormalAttribute")?) } else { None };
    b.ignore(&["m_nGroundNormalAttribute"]);
    let attribute = b.attribute("m_nAttribute")?;
    if normal.into_iter().chain([attribute]).any(|a| a.kind() != AttributeKind::Vector) {
        return Err(BuildError(Reason::Field { field: "m_nAttribute".into() }));
    }
    Ok(Built::initializer(PlaceOnGround {
        offset: b.float_input("m_flOffset")?,
        length: b.float_input("m_flMaxTraceLength")?,
        direction: b.vector_input("m_vecTraceDir")?,
        ray: b.ray(0x1C_3001 | water, ignore)?,
        miss: b.choice("m_nTraceMissBehavior")?,
        attribute,
        previous_only: b.bool("m_bSetPXYZOnly")?,
        normal,
        by_radius: b.float("m_flOffsetByRadiusFactor")?,
        preserve: usize::try_from(b.int("m_nPreserveOffsetCP")?).ok(),
    }))
}

const STAY: i64 = 0;
const KILL: i64 = 1;

/// Every line starts this far back.
const BACK: f32 = 0.1;

impl Initializer for PlaceOnGround {
    type State = ();

    fn access(&self) -> Access {
        let place = self.attribute.set();
        let moves = self.attribute == Attribute::POSITION;
        let previous = Attribute::PREVIOUS_POSITION.set();
        let writes = place | Attribute::LIFETIME.set() | self.normal.map_or(AttributeSet::EMPTY, Attribute::set);
        Access { reads: if moves { place | previous } else { place }, writes: if moves { writes | previous } else { writes }, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let offsets = self.offset.reader(cx);
        let lengths = self.length.reader(cx);
        // The engine reads the direction once, for the system's first particle (`13D34B`).
        let direction = math::unit(self.direction.reader_from_zero(cx).at(cx, new.start));
        let base = self.preserve.map(|p| cx.points.get(p).position[2]);
        for i in new {
            let place = cx.particles.vector(self.attribute, i);
            let (mut offset, length) = (offsets.at(cx, i), lengths.at(cx, i));
            let start = math::sub(place, math::scale(direction, BACK));
            let hit = cx.trace(&Ray { start, end: math::add(math::scale(direction, length), start), ..self.ray });
            let missed = hit.fraction >= 1.0 && !hit.start_solid;
            if missed && self.miss == STAY {
                continue;
            }
            if missed && self.miss == KILL {
                cx.particles.set_float(Attribute::LIFETIME, i, -1.0);
            } else {
                offset += self.by_radius * cx.particles.float(Attribute::RADIUS, i);
                if let Some(z) = base {
                    offset += start[2] - z;
                }
                // Back against the direction, whichever way the ground faces.
                let way = math::scale(direction, (length * hit.fraction - BACK) - offset);
                if !self.previous_only {
                    cx.particles.set_vector(self.attribute, i, math::add(place, way));
                }
                if self.attribute == Attribute::POSITION {
                    let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
                    cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::add(previous, way));
                }
            }
            if let Some(a) = self.normal {
                cx.particles.set_vector(a, i, hit.normal);
            }
        }
    }
}
