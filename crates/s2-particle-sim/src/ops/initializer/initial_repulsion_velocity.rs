// Moves new particles away from what is around them, found with a line to each side.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_InitialRepulsionVelocity", list: List::Initializers, engine: &[0x150F40, 0x53CF0], notes: &[], build };

struct Repulsion {
    min: Vec3,
    max: Vec3,
    ray: Ray,
    length: f32,
    length_by_radius: bool,
    /// The point the lines start at, or the one that has the way another system found.
    point: usize,
    from: From,
    /// Moves where it was too, so it gains no speed.
    translate: bool,
    proportional: bool,
    /// The children's group and the point that is told the way; the next one is told how much.
    tell: Option<(i32, i32)>,
}

enum From {
    Particle,
    Point,
    Parent,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let from = if b.bool("m_bPerParticle")? {
        b.ignore(&["m_bInherit"]);
        From::Particle
    } else if b.bool("m_bInherit")? {
        From::Parent
    } else {
        From::Point
    };
    let (child, group) = (b.int("m_nChildCP")?, b.int("m_nChildGroupID")?);
    Ok(Built::initializer(Repulsion {
        min: b.vector("m_vecOutputMin")?,
        max: b.vector("m_vecOutputMax")?,
        ray: b.ray(1, -1)?,
        length: b.float("m_flTraceLength")?,
        length_by_radius: b.bool("m_bPerParticleTR")?,
        point: b.int("m_nControlPointNumber")?.clamp(0, 63) as usize,
        from,
        translate: b.bool("m_bTranslate")?,
        proportional: b.bool("m_bProportional")?,
        tell: (child != -1).then_some((group, child)),
    }))
}

const SIDES: [Vec3; 6] = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];

impl Repulsion {
    /// The way out times how much is around, and how much. Each side is left as what it adds.
    fn look(&self, cx: &StepCx, sides: &mut [Vec3; 6], start: Vec3, length: f32) -> (Vec3, f32) {
        let (mut sum, mut much) = ([0.0; 3], 0.0);
        for side in sides {
            let hit = cx.trace(&Ray { start, end: math::add(math::scale(*side, length), start), ..self.ray });
            let near = 1.0 - hit.fraction;
            much += near;
            *side = side.map(|c| -c * near);
            sum = math::add(*side, sum);
        }
        if sum == [0.0; 3] {
            return (sum, 0.0);
        }
        (math::scale(math::unit(sum), much), much)
    }

    fn between(&self, much: f32, way: Vec3) -> Vec3 {
        std::array::from_fn(|k| ((self.max[k] - self.min[k]) * much + self.min[k]) * way[k])
    }

    fn shift(&self, cx: &mut StepCx, i: usize, by: Vec3) {
        let place = cx.particles.vector(Attribute::POSITION, i);
        cx.particles.set_vector(Attribute::POSITION, i, math::add(by, place));
        if self.translate {
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::add(by, previous));
        }
    }

    fn tell(&self, cx: &mut StepCx, way: Vec3, much: f32) {
        let Some((group, child)) = self.tell else { return };
        let children: Vec<usize> = cx.children().enumerate().filter(|(_, c)| c.group() == group).map(|(k, _)| k).collect();
        for k in children {
            for (point, value) in [(child, way), (child.wrapping_add(1), [much, 0.0, 0.0])] {
                if let Ok(point) = usize::try_from(point) {
                    cx.place_child_point(k, point, value);
                }
            }
        }
    }
}

impl Initializer for Repulsion {
    type State = ();

    fn access(&self) -> Access {
        let mut reads = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::CREATION_TIME.set();
        if self.proportional || self.length_by_radius {
            reads |= Attribute::RADIUS.set();
        }
        Access { reads, writes: Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut sides = SIDES;
        let radius = |cx: &StepCx, i| cx.particles.float(Attribute::RADIUS, i);
        if matches!(self.from, From::Particle) {
            for i in new {
                let length = if self.length_by_radius { radius(cx, i) } else { self.length };
                // Particles after the first look along what the one before made of the sides (`1512D9`).
                let (way, much) = self.look(cx, &mut sides, cx.particles.vector(Attribute::POSITION, i), length);
                let by = self.between(much, way);
                let by = if self.proportional { math::scale(by, radius(cx, i)) } else { by };
                self.shift(cx, i, by);
            }
            return;
        }
        let born = cx.particles.float(Attribute::CREATION_TIME, new.start);
        let at = |cx: &StepCx, point| cx.points.born_at_frame(point, &cx.time, born).position;
        let place = at(cx, self.point);
        let mut by = if matches!(self.from, From::Parent) {
            self.between(at(cx, self.point + 1)[0], place)
        } else {
            let (way, much) = self.look(cx, &mut sides, place, self.length);
            self.tell(cx, way, much);
            self.between(much, way)
        };
        for i in new {
            if self.proportional {
                // Each radius counts for the particles after it too (`151C1B`).
                by = math::scale(by, radius(cx, i));
            }
            self.shift(cx, i, by);
        }
    }
}
