// Holds particles to the ground they find along a direction, at once or gliding there.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_MovementPlaceOnGround", list: List::Operators, engine: &[0x1F5660, 0x1F5530], notes: &[], build };

struct PlaceOnGround {
    offset: FloatValue,
    scale_offset: bool,
    direction: VectorValue,
    length: f32,
    back: f32,
    ray: Ray,
    miss: i64,
    normal: bool,
    refs: [Option<usize>; 2],
    lerp_point: Option<usize>,
    lerp_rate: f32,
    tolerance: f32,
    preserve: Option<usize>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let solid = if b.bool("m_bIncludeShotHull")? { 0x1C_3001 } else { 0 };
    let water = if b.bool("m_bIncludeWater")? { WATER } else { 0 };
    let ignore = b.int("m_nIgnoreCP")?;
    let mut point = |field| Ok::<_, BuildError>(usize::try_from(b.int(field)?).ok());
    let (refs, lerp_point) = ([point("m_nRefCP1")?, point("m_nRefCP2")?], point("m_nLerpCP")?);
    let preserve = point("m_nPreserveOffsetCP")?;
    Ok(Built::operator(PlaceOnGround {
        offset: b.float_input("m_flOffset")?,
        scale_offset: b.bool("m_bScaleOffset")?,
        direction: b.vector_input("m_vecTraceDir")?,
        length: b.float("m_flMaxTraceLength")?,
        back: b.float("m_flTraceOffset")?,
        ray: b.ray(solid | water, ignore)?,
        miss: b.choice("m_nTraceMissBehavior")?,
        normal: b.bool("m_bSetNormal")?,
        refs,
        lerp_point,
        lerp_rate: b.float("m_flLerpRate")?,
        tolerance: b.float("m_flTolerance")?,
        preserve,
    }))
}

const STAY: i64 = 0;
const KILL: i64 = 1;

/// Where a gliding particle is headed; the creation value of the previous position holds where it comes from.
const TARGET: Attribute = Attribute::HITBOX_RELATIVE;

#[derive(Clone, Copy)]
struct Memory {
    refs: [Vec3; 2],
    lerp_point: Vec3,
    /// When the ground was looked for last.
    last: f32,
}

impl Default for Memory {
    fn default() -> Self {
        Memory { refs: [[f32::MAX; 3]; 2], lerp_point: [f32::MAX; 3], last: 0.0 }
    }
}

fn square([x, y, z]: Vec3) -> f32 {
    (y * y + x * x) + z * z
}

impl PlaceOnGround {
    fn glides(&self) -> bool {
        self.lerp_point.is_some() || self.lerp_rate > 0.0
    }

    /// Whether a line goes down for every particle, and how far between its last two targets each is; `None` to leave
    /// them alone.
    fn look(&self, memory: &mut Memory, cx: &StepCx) -> Option<(bool, f32)> {
        let waits = self.tolerance > 0.0 && (self.lerp_point.is_some() || self.refs.iter().any(Option::is_some));
        let now = cx.time.current;
        let far = |from: Vec3, to: Vec3| square(math::sub(to, from)) > self.tolerance * self.tolerance;
        let mut look = !waits && !self.glides();
        if waits {
            for (point, saved) in self.refs.iter().zip(&mut memory.refs) {
                let Some(at) = point.map(|p| cx.points.get(p).position) else { continue };
                if far(*saved, at) {
                    (look, *saved, memory.last) = (true, at, now);
                }
            }
            if let Some(at) = self.lerp_point.map(|p| cx.points.get(p).position).filter(|at| far(memory.lerp_point, *at)) {
                memory.lerp_point = at;
            }
        }
        let mut t = 0.0;
        if self.lerp_rate > 0.0 {
            let end = memory.last + self.lerp_rate;
            t = if end == memory.last { f32::from(u8::from(now - end >= 0.0)) } else { ((now - memory.last) / (end - memory.last)).clamp(0.0, 1.0) };
            if t == 1.0 && !waits {
                memory.last = now;
                look = true;
            }
        } else if let Some(p) = self.lerp_point {
            let [x, y, z] = math::sub(cx.points.get(p).position, memory.lerp_point);
            let part = ((z * z + y * y) + x * x).sqrt() / self.tolerance;
            t = if part >= 0.0 { part.min(1.0) } else { 0.0 };
        }
        (look || self.glides()).then_some((look, t))
    }

    /// The height a particle was born at above the point, kept with the target's creation value.
    fn height(&self, cx: &mut StepCx, i: usize, point: usize) -> f32 {
        let [known, other, height] = cx.particles.initial_vector(TARGET, i);
        if known != 0.0 {
            return height;
        }
        let height = cx.particles.initial_vector(Attribute::POSITION, i)[2] - cx.points.get(point).position[2];
        cx.particles.set_initial(TARGET, i, Cell::Vector([1.0, other, height]));
        height
    }
}

impl Operator for PlaceOnGround {
    type State = Memory;

    fn access(&self) -> Access {
        let previous = Attribute::PREVIOUS_POSITION.set();
        let place = Attribute::POSITION.set() | previous | TARGET.set();
        let kept = self.preserve.is_some();
        Access {
            reads: place | Attribute::RADIUS.set(),
            writes: place | Attribute::LIFETIME.set() | Attribute::NORMAL.set(),
            initial: if kept { place } else { previous },
            live: if kept { previous | TARGET.set() } else { previous },
            ..Access::default()
        }
    }

    // The engine keeps the memory over a restart: the class has no slot 21.
    fn restart(&self, _: &mut Memory, _: &mut StepCx) {}

    fn run(&self, memory: &mut Memory, cx: &mut StepCx, _: f32) {
        let offsets = self.offset.reader(cx);
        let mut directions = self.direction.reader(cx);
        let Some((mut look, t)) = self.look(memory, cx) else { return };
        let glides = self.glides();
        for i in 0..cx.particles.len() {
            let direction = math::unit(directions.at(cx, i));
            let mut offset = offsets.at(cx, i);
            if self.scale_offset {
                offset *= cx.particles.float(Attribute::RADIUS, i);
            }
            let length = if self.miss == STAY { self.length } else { self.length.max(offset + self.back) };
            if let Some(p) = self.preserve {
                offset += self.height(cx, i, p);
            }
            let mut place = cx.particles.vector(Attribute::POSITION, i);
            let mut previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            let way = math::sub(place, previous);
            let mut from = cx.particles.initial_vector(Attribute::PREVIOUS_POSITION, i);
            let mut target = cx.particles.vector(TARGET, i);
            if glides && target == [0.0; 3] {
                // Those after it look for the ground too.
                (look, from, target) = (true, place, place);
            }
            if look {
                let start = math::sub(place, math::scale(direction, self.back));
                let hit = cx.trace(&Ray { start, end: math::add(math::scale(direction, length), start), ..self.ray });
                let missed = hit.fraction == 1.0;
                if missed && self.miss == STAY {
                    continue;
                }
                if missed && self.miss == KILL {
                    cx.particles.set_float(Attribute::LIFETIME, i, -1.0);
                } else {
                    let up = if self.normal { hit.normal } else { direction.map(|c| -c) };
                    if self.normal {
                        cx.particles.set_vector(Attribute::NORMAL, i, up);
                    }
                    let ground = math::add(math::scale(up, offset), hit.position);
                    if glides {
                        cx.particles.set_initial(Attribute::PREVIOUS_POSITION, i, Cell::Vector(target));
                        cx.particles.set_vector(TARGET, i, ground);
                        (from, target) = (target, ground);
                    } else {
                        (place, previous) = (ground, math::sub(ground, way));
                    }
                }
            }
            if glides {
                place = std::array::from_fn(|k| {
                    let along = direction[k].abs();
                    ((target[k] - from[k]) * t + from[k]) * along + (1.0 - along) * place[k]
                });
                previous = math::sub(place, way);
            }
            cx.particles.set_vector(Attribute::POSITION, i, place);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
        }
    }
}
