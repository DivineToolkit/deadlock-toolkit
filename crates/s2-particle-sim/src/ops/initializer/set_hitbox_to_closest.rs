// Gives new particles the hitbox or bone nearest to them of the model at a control point, and may move them onto it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_SetHitboxToClosest",
    list: List::Initializers,
    engine: &[0x12F4F0, 0x123B00, 0x4EB80],
    notes: &[Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here")],
    build,
};

struct Closest {
    hitboxes: HitboxInput,
    point: usize,
    search: Search,
    scale: VectorValue,
    ratio: FloatValue,
    moves: bool,
}

/// How the client looks for the nearest place (`1867180`).
#[derive(Clone, Copy)]
struct Search {
    /// The only hitbox, or the last one when there are fewer; any below 0.
    wanted: i32,
    /// Whether the nearest place in each counts and not its origin.
    surface: bool,
    volume: Volume,
}

/// What a hitbox is taken for.
#[derive(Clone, Copy, PartialEq)]
enum Volume {
    Box,
    Capsule,
    /// Between a capsule's and a box's.
    Hybrid,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let surface = b.bool("m_bUseClosestPointOnHitbox")?;
    if !surface {
        b.differs(Reason::Random { what: "the place in the nearest hitbox" });
    }
    let volume = match b.choice("m_nTestType")? {
        0 => Volume::Box,
        1 => Volume::Capsule,
        _ => Volume::Hybrid,
    };
    let closest = Closest {
        hitboxes: b.hitboxes(Some(point))?,
        point,
        search: Search { wanted: b.int("m_nDesiredHitbox")?, surface, volume },
        scale: b.vector_input("m_vecHitBoxScale")?,
        ratio: b.float_input("m_flHybridRatio")?,
        moves: b.bool("m_bUpdatePosition")?,
    };
    Ok(Built::initializer(closest))
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    (a[2] * b[2] + a[1] * b[1]) + a[0] * b[0]
}

/// The place nearest to `p` in a round volume along a line (client `22E3910`).
fn in_capsule([a, b]: [Vec3; 2], radius: f32, p: Vec3) -> Vec3 {
    let along = math::sub(b, a);
    let part = dot(math::sub(p, a), along);
    let length = dot(along, along);
    let axis = if part > 0.0 {
        if part <= length {
            math::add(math::scale(along, part / length), a)
        } else {
            b
        }
    } else {
        a
    };
    let [x, y, z] = math::sub(p, axis);
    let distance = ((y * y + x * x) + z * z).sqrt();
    if radius + f32::EPSILON < distance {
        math::add(math::scale([x, y, z], radius / distance), axis)
    } else {
        p
    }
}

/// The ends and the radius of the capsule that a box is taken for: along its longest side, as thick as half the mean of the others.
fn capsule(b: &Placed) -> ([Vec3; 2], f32) {
    let mut sides = math::sub(b.maxs, b.mins);
    let [x, y, z] = sides;
    let k = if x >= y && x >= z {
        0
    } else if y >= x && y >= z {
        1
    } else {
        2
    };
    let longest = std::mem::take(&mut sides[k]);
    let radius = ((sides[1] + sides[0]) + sides[2]) * 0.25;
    let middle = math::add(b.maxs, b.mins).map(|v| v * 0.5);
    let mut half = [0.0; 3];
    half[k] = longest * 0.5 - radius;
    ([math::add(half, middle), math::sub(middle, half)], radius)
}

impl Volume {
    /// The place nearest to `p`, both in the space of the box.
    fn nearest(self, b: &Placed, p: Vec3, ratio: f32) -> Vec3 {
        let on_box = || std::array::from_fn(|k| b.mins[k].max(p[k].min(b.maxs[k])));
        if self == Volume::Box {
            return on_box();
        }
        let (ends, radius) = capsule(b);
        let round = in_capsule(ends, radius, p);
        if self == Volume::Capsule {
            return round;
        }
        let on_box: Vec3 = on_box();
        std::array::from_fn(|k| (on_box[k] - round[k]) * ratio + round[k])
    }
}

impl Search {
    /// The hitbox for a position and the place in it. `chance` has a number for each axis.
    fn find(&self, hitboxes: &[Placed], p: Vec3, scale: Vec3, ratio: f32, chance: Vec3) -> (usize, Vec3) {
        let mut best = (0, [0.0; 3]);
        let Some(last) = hitboxes.len().checked_sub(1) else { return best };
        let (first, last) = usize::try_from(self.wanted).map_or((0, last), |wanted| (wanted.min(last), wanted.min(last)));
        best.0 = if self.wanted < 0 { 0 } else { first };
        let mut nearest = f32::MAX;
        for (i, b) in hitboxes.iter().enumerate().take(last + 1).skip(first) {
            let (from, to) = if self.surface {
                let from = b.transform.relative(p);
                (from, self.volume.nearest(b, from, ratio))
            } else {
                (p, b.transform.position)
            };
            let [x, y, z] = math::sub(from, to);
            let distance = (y * y + x * x) + z * z;
            let sides = math::sub(b.maxs, b.mins);
            let nearer = nearest > distance;
            if !nearer || (self.surface && sides == [0.0; 3]) {
                continue;
            }
            nearest = distance;
            let relative = |k: usize| {
                if self.surface {
                    let middle = (sides[k] * 0.5 + b.mins[k]) / sides[k];
                    (((to[k] / sides[k] + 0.5) - middle) - 0.5) * scale[k] + 0.5
                } else {
                    let high = scale[k] * 0.5 + 0.5;
                    let low = 1.0 - high;
                    (high - low) * chance[k] + low
                }
            };
            best = (i, std::array::from_fn(relative));
        }
        best
    }
}

impl Initializer for Closest {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::HITBOX.set() | Attribute::HITBOX_RELATIVE.set();
        let moved = if self.moves { Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() } else { AttributeSet::EMPTY };
        Access { reads: Attribute::POSITION.set(), writes: writes | moved, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, false) else { return };
        // A point that nothing ever set.
        if !cx.points.is_given(self.point) && cx.model_bounds(&self.hitboxes).is_none() {
            return;
        }
        let scale = self.scale.collection(cx);
        let ratio = self.ratio.collection(cx);
        // The game takes these from numbers it shares between everything; here they leave the effect's own alone.
        let chance = cx.random.seed().wrapping_add(cx.random.queries());
        for i in new {
            let chance = std::array::from_fn(|k| cx.random.at(chance.wrapping_add((3 * i + k) as i32)));
            let (hitbox, relative) = self.search.find(&hitboxes.now, cx.particles.vector(Attribute::POSITION, i), scale, ratio, chance);
            if cx.is_pending(Attribute::HITBOX_RELATIVE) {
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, relative);
            }
            if cx.is_pending(Attribute::HITBOX) {
                cx.particles.set(Attribute::HITBOX, i, Cell::Int(hitbox as i32));
            }
            if self.moves {
                if let Some(b) = hitboxes.now.get(hitbox) {
                    let position = b.at(cx.particles.vector(Attribute::HITBOX_RELATIVE, i));
                    cx.particles.set_vector(Attribute::POSITION, i, position);
                    cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(position: Vec3, mins: Vec3, maxs: Vec3) -> Placed {
        Placed { mins, maxs, transform: Transform { position, ..Transform::IDENTITY }, volume: 1.0 }
    }

    const ANY: Search = Search { wanted: -1, surface: true, volume: Volume::Box };

    #[test]
    fn the_surface_nearest_wins_over_the_nearest_middle() {
        // A long one whose middle is far, and a small one.
        let all = [cube([50.0, 0.0, 0.0], [-45.0, -1.0, -1.0], [45.0, 1.0, 1.0]), cube([-10.0, 0.0, 0.0], [-1.0; 3], [1.0; 3])];
        assert_eq!(ANY.find(&all, [1.0, 0.0, 0.0], [1.0; 3], 0.0, [0.5; 3]), (0, [0.0, 0.5, 0.5]));
        assert_eq!(Search { surface: false, ..ANY }.find(&all, [1.0, 0.0, 0.0], [0.5; 3], 0.0, [0.0, 0.5, 1.0]), (1, [0.25, 0.5, 0.75]));
    }

    #[test]
    fn a_wanted_one_past_the_last_is_the_last() {
        let all = [cube([0.0; 3], [-1.0; 3], [1.0; 3]), cube([9.0; 3], [-1.0; 3], [1.0; 3])];
        assert_eq!(Search { wanted: 7, ..ANY }.find(&all, [0.0; 3], [1.0; 3], 0.0, [0.0; 3]).0, 1);
        assert_eq!(ANY.find(&[], [0.0; 3], [1.0; 3], 0.0, [0.0; 3]), (0, [0.0; 3]));
    }

    #[test]
    fn a_scale_draws_the_place_to_the_middle() {
        let all = [cube([0.0; 3], [-2.0; 3], [2.0; 3])];
        assert_eq!(ANY.find(&all, [9.0, -9.0, 1.0], [0.5; 3], 0.0, [0.0; 3]).1, [0.75, 0.25, 0.625]);
    }

    #[test]
    fn a_capsule_lies_along_the_longest_side() {
        // Radius 2, and 10 long between the middles of its ends.
        let b = cube([0.0; 3], [-2.0, -7.0, -2.0], [2.0, 7.0, 2.0]);
        assert_eq!(capsule(&b), ([[0.0, 5.0, 0.0], [0.0, -5.0, 0.0]], 2.0));
        assert_eq!(Volume::Capsule.nearest(&b, [0.0, 20.0, 0.0], 0.0), [0.0, 7.0, 0.0]);
        assert_eq!(Volume::Capsule.nearest(&b, [10.0, 1.0, 0.0], 0.0), [2.0, 1.0, 0.0]);
        assert_eq!(Volume::Capsule.nearest(&b, [1.0, 1.0, 0.0], 0.0), [1.0, 1.0, 0.0]);
        // Halfway between the capsule's (2, 1, 0) and the box's.
        assert_eq!(Volume::Hybrid.nearest(&b, [10.0, 1.0, 10.0], 1.0), [2.0, 1.0, 2.0]);
    }

    #[test]
    fn a_hitbox_without_a_size_is_passed_over() {
        let all = [cube([0.0; 3], [1.0; 3], [1.0; 3]), cube([5.0, 0.0, 0.0], [-1.0; 3], [1.0; 3])];
        assert_eq!(ANY.find(&all, [0.0; 3], [1.0; 3], 0.0, [0.0; 3]).0, 1);
    }
}
