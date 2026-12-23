// Places new particles one after another along a curve between control points, the older of the two classes.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_CreateSequentialPath", list: List::Initializers, engine: &[0x150880, 0x1506C0, 0x150780, 0x150810, 0x4D1A0], notes: &[], build };

struct Path {
    spread: f32,
    count: f32,
    looped: bool,
    pairs: bool,
    save: bool,
    start: i32,
    mid: i32,
    end: i32,
    shape: math::PathShape,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let spread = b.float("m_fMaxDistance")?;
    let count = b.float("m_flNumToAssign")?;
    let looped = b.bool("m_bLoop")?;
    let pairs = b.bool("m_bCPPairs")?;
    let save = b.bool("m_bSaveOffset")?;
    let path = b.object("m_PathParams", |o| {
        let start = o.int("m_nStartControlPointNumber")?.clamp(0, 63);
        let mid = o.int("m_nMidControlPointNumber")?.clamp(-1, 63);
        let end = o.int("m_nEndControlPointNumber")?.clamp(0, 63);
        let bulge = (o.int("m_nBulgeControl")?, o.float("m_flBulge")?, o.float("m_flMidPoint")?);
        let offsets = [o.vector("m_vStartPointOffset")?, o.vector("m_vMidPointOffset")?, o.vector("m_vEndOffset")?];
        Ok((start, mid, end, bulge, offsets))
    })?;
    let (start, mid, end, (bulge_control, bulge, mid_point), offsets) = path;
    let shape = math::PathShape { offsets, bulge_control, bulge, mid_point };
    Ok(Built::initializer(Path { spread, count, looped, pairs, save, start, mid, end, shape }))
}

/// Where on the path the next particle goes, and how it moves on from there.
#[derive(Clone, Default)]
struct Progress {
    /// The part of the way along one curve.
    at: f32,
    /// What is added when the part has left the curve.
    over: f32,
    /// The point a pair's curve starts at.
    pair: f32,
    step: f32,
    pair_step: f32,
}

/// Where a point was at a particle's birth, between the frame before and now.
fn at_birth(cx: &StepCx, point: i32, born: f32) -> Vec3 {
    let point = point.clamp(0, 63) as usize;
    let now = cx.points.get(point).position;
    let time = cx.time;
    if time.dt == 0.0 {
        return now;
    }
    let part = ((time.dt - (time.current - born)) / time.dt).max(0.0);
    let before = cx.points.previous(point).position;
    std::array::from_fn(|k| (now[k] - before[k]) * part + before[k])
}

impl Path {
    /// The state of a new system, and of one started again.
    fn fresh(&self) -> Progress {
        let step = if self.count <= 1.0 { 0.0 } else { 1.0 / (self.count - 1.0) };
        let mut progress = Progress { at: 0.0, over: -1.0, pair: 0.0, step, pair_step: 0.0 };
        if self.pairs {
            progress.pair = self.start as f32;
            let legs = self.end - self.start;
            if legs > 1 && self.count > 1.0 {
                progress.step = legs as f32 * step;
                progress.pair_step = progress.step;
            }
        }
        progress
    }

    /// Brings the place back onto the path and gives the two points of its curve.
    fn settle(&self, p: &mut Progress) -> [i32; 2] {
        let mut ends = [self.start, self.end];
        if self.pairs {
            let whole = math::truncate(p.pair);
            if whole > self.end || whole < self.start {
                if self.looped {
                    p.pair = self.start as f32;
                } else {
                    p.pair_step = -p.pair_step;
                    p.step = -p.step;
                    p.pair += p.pair_step + p.pair_step;
                    p.over = -p.over;
                    p.at += p.step + p.step;
                }
            }
            let from = math::truncate(p.pair);
            ends = [from, if from == self.end { from } else { from.wrapping_add(1) }];
        }
        if p.at > 1.000_000_1 || p.at < 0.0 {
            if self.looped || self.pairs {
                p.at += p.over;
            } else {
                p.step = -p.step;
                p.over = -p.over;
                p.at += p.step + p.step;
            }
        }
        ends
    }

    /// The curve between two points for a particle born at `born`.
    fn curve(&self, cx: &StepCx, [from, to]: [i32; 2], born: f32) -> [Vec3; 3] {
        let ends = [at_birth(cx, from, born), at_birth(cx, to, born)];
        let through = (self.mid >= 0).then(|| at_birth(cx, self.mid, born));
        let forward = cx.points.get(if self.shape.bulge_control == 2 { to } else { from }.clamp(0, 63) as usize).forward;
        // Drawn at the system's seed itself, without counting.
        self.shape.curve(ends, through, forward, [0, 1, 2].map(|k| cx.random.drawn(k)))
    }
}

impl Initializer for Path {
    type State = Progress;

    fn access(&self) -> Access {
        // The last one is named even where nothing is saved in it.
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::HITBOX_RELATIVE.set();
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn create(&self, _: &mut Random) -> Progress {
        self.fresh()
    }

    fn restart(&self, progress: &mut Progress, _: &mut StepCx) {
        *progress = self.fresh();
    }

    fn run(&self, progress: &mut Progress, cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            let [from, to] = self.settle(progress);
            let t = progress.at;
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let [start, mid, end] = self.curve(cx, [from, to], born);
            let query = cx.random.reserve(3);
            let low = -self.spread;
            let position: Vec3 = std::array::from_fn(|k| {
                let a = (mid[k] - start[k]) * t + start[k];
                let b = (end[k] - mid[k]) * t + mid[k];
                let jitter = (self.spread - low) * cx.random.drawn(query.wrapping_add(k as i32)) + low;
                ((b - a) * t + a) + jitter
            });
            cx.particles.set_vector(Attribute::POSITION, i, position);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
            if self.save {
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, [t, from as f32, to as f32]);
            }
            progress.at += progress.step;
            progress.pair += progress.pair_step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(count: f32, looped: bool, pairs: bool, end: i32) -> Path {
        let shape = math::PathShape { offsets: [[0.0; 3]; 3], bulge_control: 0, bulge: 0.0, mid_point: 0.5 };
        Path { spread: 0.0, count, looped, pairs, save: false, start: 0, mid: -1, end, shape }
    }

    /// The part and the points of the first `N` particles.
    fn walk<const N: usize>(path: &Path) -> [(f32, [i32; 2]); N] {
        let mut p = path.fresh();
        [(); N].map(|()| {
            let ends = path.settle(&mut p);
            let t = p.at;
            p.at += p.step;
            p.pair += p.pair_step;
            (t, ends)
        })
    }

    // 1506C0
    #[test]
    fn the_step_fits_the_count_into_the_pairs() {
        assert_eq!(path(5.0, false, false, 1).fresh().step, 0.25);
        let pairs = path(5.0, false, true, 2).fresh();
        assert_eq!([pairs.step, pairs.pair_step], [0.5, 0.5]);
        // One pair has no step along the points.
        let one = path(5.0, false, true, 1).fresh();
        assert_eq!([one.step, one.pair_step], [0.25, 0.0]);
        assert_eq!(path(1.0, false, false, 1).fresh().step, 0.0);
    }

    // 150ACA to 150B3F: without a loop it turns back at the end.
    #[test]
    fn the_end_turns_back_or_starts_over() {
        let parts = |p: &Path| walk::<6>(p).map(|(t, _)| t);
        assert_eq!(parts(&path(3.0, false, false, 1)), [0.0, 0.5, 1.0, 0.5, 0.0, 0.5]);
        assert_eq!(parts(&path(3.0, true, false, 1)), [0.0, 0.5, 1.0, 0.5, 1.0, 0.5]);
    }

    // 1509B6 to 150A5F
    #[test]
    fn pairs_take_one_curve_after_another() {
        let got = walk::<5>(&path(5.0, true, true, 2));
        assert_eq!(got, [(0.0, [0, 1]), (0.5, [0, 1]), (1.0, [1, 2]), (0.5, [1, 2]), (1.0, [2, 2])]);
    }

    #[test]
    fn without_a_count_every_particle_takes_the_start() {
        assert_eq!(walk::<3>(&path(0.0, false, false, 1)).map(|(t, _)| t), [0.0; 3]);
    }
}
