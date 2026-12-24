// Places new particles where hitboxes of the model at a control point cross a height, and ends those that find none.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_CreateOnModelAtHeight",
    list: List::Initializers,
    engine: &[0x12DE60, 0x4FF60, 0x123B00, 0x4EB80],
    notes: &[Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here")],
    build,
};

struct AtHeight {
    hitboxes: HitboxInput,
    point: usize,
    /// The control point the height is measured from instead.
    height_point: Option<usize>,
    height: FloatValue,
    force_z: bool,
    scale: VectorValue,
    bias: VectorValue,
    /// Whether the bias looks from the middle of each hitbox and not from the control point.
    from_hitbox: bool,
    local: bool,
    prefers_moving: bool,
    velocity_scale: FloatValue,
    max_velocity: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // The game does not answer where the water is (client slot 58).
    b.ignore(&["m_bUseWaterHeight"]);
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let at_height = AtHeight {
        hitboxes: b.hitboxes(Some(point))?,
        point,
        height_point: usize::try_from(b.int("m_nHeightCP")?.min(63)).ok(),
        height: b.float_input("m_flDesiredHeight")?,
        force_z: b.bool("m_bForceZ")?,
        scale: b.vector_input("m_vecHitBoxScale")?,
        bias: b.vector_input("m_vecDirectionBias")?,
        from_hitbox: b.choice("m_nBiasType")? == 1,
        local: b.bool("m_bLocalCoords")?,
        prefers_moving: b.bool("m_bPreferMovingBoxes")?,
        velocity_scale: b.float_input("m_flHitboxVelocityScale")?,
        max_velocity: b.float_input("m_flMaxBoneVelocity")?,
    };
    if at_height.velocity_scale.literal() != Some(0.0) {
        b.differs(Reason::Random { what: "the speed of the hitboxes at the first particles" });
    }
    Ok(Built::initializer(at_height))
}

/// Whether the least and the greatest corner lie on both sides of a height.
fn crosses(b: &Placed, height: f32) -> bool {
    let (a, b) = (b.transform.place(b.mins)[2], b.transform.place(b.maxs)[2]);
    (height >= a && b >= height) || (height >= b && a >= height)
}

fn is_finite(t: &Transform) -> bool {
    t.position.iter().chain(&t.rotation).all(|v| v.is_finite())
}

/// What the places are drawn from.
struct Search<'a> {
    hitboxes: &'a Hitboxes,
    /// Those that cross the height.
    crossing: &'a [usize],
    scale: Vec3,
    bias: Vec3,
    from: Vec3,
}

impl AtHeight {
    /// The hitbox of one particle, the place in it and where that is (`4FF60`).
    fn pick(&self, s: &Search<'_>, random: &mut Random) -> Option<(usize, Vec3, Vec3)> {
        let high = s.scale.map(|s| s * 0.5 + 0.5);
        let low = high.map(|h| 1.0 - h);
        let tries = if s.bias.iter().any(|b| b.abs() >= 0.000_1) { 6 } else { 2 };
        let (mut best, mut score) = (None, -1.0e20);
        for _ in 0..tries {
            let at = truncate(s.crossing.len() as f32 * random.query()).max(0) as usize;
            // The seed counts twice.
            let q = random.reserve(3).wrapping_add(random.seed());
            let relative: Vec3 = std::array::from_fn(|j| (high[j] - low[j]) * random.drawn(q.wrapping_add(j as i32)) + low[j]);
            let luck = random.query() * 72.0;
            let Some((k, hitbox)) = s.crossing.get(at).and_then(|k| Some((*k, s.hitboxes.now.get(*k)?))) else { continue };
            let from = if self.from_hitbox { hitbox.transform.place(std::array::from_fn(|j| (hitbox.maxs[j] - hitbox.mins[j]) * 0.5)) } else { s.from };
            let position = hitbox.at(relative);
            let [x, y, z] = math::mul(math::sub(position, from), s.bias);
            let mut new = ((z + y) + x) + luck;
            if self.prefers_moving && s.hitboxes.have_moved() {
                if let Some(before) = s.hitboxes.before.get(k) {
                    let [x, y, z] = math::sub(hitbox.transform.position, before.transform.position).map(|d| d * d);
                    new *= ((x + y) + z).sqrt();
                }
            }
            if new.partial_cmp(&score).is_none_or(|o| o.is_gt()) {
                (score, best) = (new, Some((k, relative, position)));
            }
        }
        best
    }

    /// How a hitbox moves, as particles take it over.
    fn velocity(hitboxes: &Hitboxes, k: usize, scale: f32, max: f32) -> Option<Vec3> {
        let (now, before) = (hitboxes.now.get(k)?, hitboxes.before.get(k)?);
        let time = hitboxes.time - hitboxes.time_before;
        if scale == 0.0 || !is_finite(&before.transform) || time <= 0.0 {
            return None;
        }
        let v = math::sub(now.transform.position, before.transform.position).map(|d| (d / time) * scale);
        let fast = max > 0.0 && (v[1] * v[1] + v[0] * v[0]) + v[2] * v[2] > max * max;
        Some(if fast { math::scale(math::unit(v), max) } else { v })
    }
}

impl Initializer for AtHeight {
    type State = ();

    fn access(&self) -> Access {
        let places = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::HITBOX.set() | Attribute::HITBOX_RELATIVE.set();
        Access { writes: places | Attribute::LIFETIME.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, false) else { return };
        let at = cx.points.get(self.point);
        let height = cx.points.get(self.height_point.unwrap_or(self.point)).position[2] + self.height.collection(cx);
        let scale = self.scale.collection(cx);
        let mut bias = self.bias.collection(cx);
        let velocity_scale = self.velocity_scale.collection(cx);
        let max_velocity = self.max_velocity.collection(cx);
        if self.local {
            bias = math::turn(&std::array::from_fn(|k| [at.forward[k], at.left[k], at.up[k]]), bias);
        }
        let crossing: Vec<usize> = hitboxes.now.iter().enumerate().filter(|(_, b)| crosses(b, height)).map(|(k, _)| k).collect();
        if crossing.is_empty() {
            new.for_each(|i| cx.particles.set_float(Attribute::LIFETIME, i, 0.0));
            return;
        }
        let search = Search { hitboxes: &hitboxes, crossing: &crossing, scale, bias, from: at.position };
        for i in new {
            let Some((k, relative, mut position)) = self.pick(&search, &mut cx.random) else { continue };
            if self.force_z {
                position[2] = height;
            }
            cx.particles.set_vector(Attribute::POSITION, i, position);
            if cx.is_pending(Attribute::HITBOX_RELATIVE) {
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, relative);
            }
            if cx.is_pending(Attribute::HITBOX) {
                cx.particles.set(Attribute::HITBOX, i, Cell::Int(k as i32));
            }
            if cx.is_pending(Attribute::PREVIOUS_POSITION) {
                let moved = Self::velocity(&hitboxes, k, velocity_scale, max_velocity);
                let before = moved.map_or(position, |v| math::sub(position, v.map(|v| cx.time.dt * v)));
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, before);
            }
        }
    }
}
