// Puts a control point where a line from another one meets the world.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointToImpactPoint", list: List::PreEmission, engine: &[0x289180, 0x2890E0, 0x289150, 0x367190], notes: &[], build };

struct Impact {
    from: usize,
    to: usize,
    /// Seconds between two looks; below 0 there is only one.
    rate: f32,
    length: FloatValue,
    start_offset: f32,
    offset: f32,
    /// None goes along the point's forward.
    direction: Vec3,
    ray: Ray,
    to_end: bool,
    nearest: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut point = |field| b.int(field).map(|i| i.clamp(0, 63) as usize);
    let (from, to) = (point("m_nCPIn")?, point("m_nCPOut")?);
    let nearest = b.bool("m_bTraceToClosestSurface")?;
    let water = if b.bool("m_bIncludeWater")? { WATER } else { 0 };
    Ok(Built::operator(Impact {
        from,
        to,
        rate: b.float("m_flUpdateRate")?,
        length: b.float_input("m_flTraceLength")?,
        start_offset: b.float("m_flStartOffset")?,
        offset: b.float("m_flOffset")?,
        direction: math::unit(b.vector("m_vecTraceDir")?),
        // The game's line goes through the object that owns the effect (+504), which nothing here is.
        ray: b.ray(if nearest { u64::MAX } else { 0xC_3001 | water }, -1)?,
        to_end: b.bool("m_bSetToEndpoint")?,
        nearest,
    }))
}

// `572B30`
const SIDES: [Vec3; 6] = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];

/// When to look again.
#[derive(Clone)]
struct Next(f32);

impl Default for Next {
    fn default() -> Self {
        Next(-1.0)
    }
}

fn back([x, y, z]: Vec3) -> Vec3 {
    [-x, -y, -z]
}

impl Impact {
    /// What a line meets and the way it went.
    fn look(&self, cx: &mut StepCx) -> (Hit, Vec3) {
        let length = self.length.collection(cx);
        let point = cx.points.get(self.from);
        let along = |way: Vec3| {
            let start = math::add(math::scale(way, self.start_offset), point.position);
            cx.trace(&Ray { start, end: math::add(math::scale(way, length), start), ..self.ray })
        };
        let way = if self.direction == [0.0; 3] { point.forward } else { self.direction };
        if !self.nearest {
            return (along(way), way);
        }
        let nothing = Hit { fraction: 1.0, position: [0.0; 3], normal: [0.0; 3], start_solid: false, is_world: true };
        let mut found = (nothing, way);
        let mut least = f32::MAX;
        for side in SIDES {
            let hit = along(side);
            let [x, y, z] = math::sub(hit.position, point.position);
            let far = (y * y + x * x) + z * z;
            if hit.fraction != 1.0 && least > far {
                (found, least) = ((hit, side), far);
            }
        }
        found
    }
}

impl Operator for Impact {
    type State = Next;

    fn access(&self) -> Access {
        Access::default()
    }

    // It has no slot 21, so a restart does not make it look sooner.
    fn restart(&self, _: &mut Next, _: &mut StepCx) {}

    fn run(&self, next: &mut Next, cx: &mut StepCx, _: f32) {
        let now = cx.time.current;
        if next.0 > now {
            return;
        }
        next.0 = if self.rate >= 0.0 { self.rate + now } else { f32::MAX };
        let (hit, way) = self.look(cx);
        let forward = if hit.fraction < 1.0 || self.to_end {
            cx.place_point(self.to, math::add(math::scale(way, -self.offset), hit.position));
            if hit.normal.iter().any(|c| c.abs() >= 0.01) {
                hit.normal
            } else {
                back(way)
            }
        } else if self.direction != [0.0; 3] {
            back(self.direction)
        } else {
            return;
        };
        let (left, up) = math::basis(forward);
        cx.orient_point(self.to, [forward, left, up]);
    }
}
