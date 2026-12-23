// Carries particles along with the path they were created on, at the places they saved.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_LockToSavedSequentialPathV2", list: List::Operators, engine: &[0x1FD9F0, 0x1FD860, 0x4D1A0], notes: &[], build };

struct Lock {
    mid: i32,
    end: i32,
    /// Takes each particle's end from what it saved, not from the path.
    pairs: bool,
    shape: math::PathShape,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let pairs = b.bool("m_bCPPairs")?;
    let (start, mid, end, shape) = b.object("m_PathParams", |o| {
        let start = o.int("m_nStartControlPointNumber")?.clamp(0, 63);
        let mid = o.int("m_nMidControlPointNumber")?.clamp(-1, 63);
        let end = o.int("m_nEndControlPointNumber")?.clamp(0, 63);
        let offsets = [o.vector("m_vStartPointOffset")?, o.vector("m_vMidPointOffset")?, o.vector("m_vEndOffset")?];
        let shape = math::PathShape { offsets, bulge_control: o.int("m_nBulgeControl")?, bulge: o.float("m_flBulge")?, mid_point: o.float("m_flMidPoint")? };
        Ok((start, mid, end, shape))
    })?;
    // The engine does not use these.
    b.ignore(&["m_flFadeStart", "m_flFadeEnd"]);
    // Points next to each other are no pairs.
    let pairs = pairs && (end - start).abs() > 1;
    Ok(Built::operator(Lock { mid, end, pairs, shape }))
}

/// The curves of the step before, by the point they start at.
#[derive(Debug, Clone, Default)]
struct Curves(Vec<(usize, [Vec3; 3])>);

/// The point of a path with three control places at `t`.
fn along([start, mid, end]: [Vec3; 3], t: f32) -> Vec3 {
    std::array::from_fn(|k| {
        let a = (mid[k] - start[k]) * t + start[k];
        let b = (end[k] - mid[k]) * t + mid[k];
        (b - a) * t + a
    })
}

impl Lock {
    /// The curve between two points as they were at `at`.
    fn curve(&self, cx: &StepCx, from: usize, to: usize, at: f32) -> [Vec3; 3] {
        let dt = cx.time.dt;
        let place = |point: usize| {
            let (now, before) = (cx.points.get(point).position, cx.points.previous(point).position);
            if dt == 0.0 {
                return now;
            }
            let part = (dt - (cx.time.current - at)).max(0.0) / dt;
            std::array::from_fn(|k| (now[k] - before[k]) * part + before[k])
        };
        let through = (self.mid >= 0).then(|| place(self.mid as usize));
        let forward = cx.points.get(if self.shape.bulge_control == 2 { to } else { from }).forward;
        self.shape.curve([place(from), place(to)], through, forward, [0, 1, 2].map(|k| cx.random.drawn(k)))
    }
}

impl Operator for Lock {
    type State = Curves;

    fn access(&self) -> Access {
        let index = Attribute::new(14).map_or(AttributeSet::EMPTY, Attribute::set);
        Access {
            reads: Attribute::CREATION_TIME.set() | index | Attribute::HITBOX_RELATIVE.set(),
            writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(),
            ..Access::default()
        }
    }

    // The strength is not used.
    fn run(&self, curves: &mut Curves, cx: &mut StepCx, _: f32) {
        let dt = cx.time.dt;
        // Without a step the engine would write what is no number.
        if dt == 0.0 {
            return;
        }
        let per = 1.0 / dt;
        // Now and the step before, for each start a particle has.
        let mut seen: [Option<[[Vec3; 3]; 2]>; 64] = [None; 64];
        for i in 0..cx.particles.len() {
            let [t, from, to] = cx.particles.vector(Attribute::HITBOX_RELATIVE, i);
            let from = math::truncate(from).clamp(0, 63) as usize;
            let to = if self.pairs { math::truncate(to).clamp(0, 63) as usize } else { self.end as usize };
            let [now, before] = *seen[from].get_or_insert_with(|| {
                let now = self.curve(cx, from, to, cx.time.current);
                let kept = curves.0.iter().find(|(start, _)| *start == from).map(|(_, c)| *c);
                [now, kept.unwrap_or_else(|| self.curve(cx, from, to, cx.time.current - dt))]
            });
            let moved = math::sub(along(now, t), along(before, t));
            let part = cx.age(i).min(dt) * per;
            let by = math::scale(moved, part);
            for field in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
                let v = math::add(by, cx.particles.vector(field, i));
                cx.particles.set_vector(field, i, v);
            }
        }
        curves.0 = seen.iter().enumerate().filter_map(|(start, c)| c.map(|[now, _]| (start, now))).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1FDE30 to 1FE000
    #[test]
    fn a_place_on_the_curve() {
        let curve = [[0.0; 3], [2.0, 4.0, 0.0], [4.0, 0.0, 0.0]];
        assert_eq!([along(curve, 0.0), along(curve, 0.5), along(curve, 1.0)], [[0.0; 3], [2.0, 2.0, 0.0], [4.0, 0.0, 0.0]]);
        assert_eq!(along(curve, 0.25), [1.0, 1.5, 0.0]);
    }

    #[test]
    fn a_straight_path_is_followed_evenly() {
        let straight = [[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        assert_eq!(along(straight, 0.75), [1.5, 0.0, 0.0]);
    }

    #[test]
    fn nothing_is_kept_at_first() {
        assert!(Curves::default().0.is_empty());
    }
}
