// Places new particles one after another along a curve between control points.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_CreateSequentialPathV2", list: List::Initializers, engine: &[0x14F800, 0x14F200, 0x14F930, 0x14F230, 0x4D1A0], notes: &[], build };

struct Path {
    spread: FloatValue,
    count: FloatValue,
    looped: bool,
    pairs: bool,
    save: bool,
    start: i32,
    mid: i32,
    end: i32,
    /// Which way the pairs run, and how many there are.
    way: i32,
    legs: i32,
    bulge_control: i32,
    bulge: f32,
    mid_point: f32,
    offsets: [Vec3; 3],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let spread = b.float_input("m_fMaxDistance")?;
    let count = b.float_input("m_flNumToAssign")?;
    let looped = b.bool("m_bLoop")?;
    let mut pairs = b.bool("m_bCPPairs")?;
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
    let way = if end >= start { 1 } else { -1 };
    let legs = if pairs { (end - start).abs() } else { 1 };
    pairs &= legs > 1;
    Ok(Built::initializer(Path { spread, count, looped, pairs, save, start, mid, end, way, legs, bulge_control, bulge, mid_point, offsets }))
}

/// Where on the path the next particle goes.
#[derive(Clone)]
struct Progress {
    at: f32,
    step: f32,
    /// The count the step was worked out for.
    count: f32,
}

impl Default for Progress {
    fn default() -> Self {
        Progress { at: 0.0, step: 0.0, count: f32::from_bits(0x0080_0000) }
    }
}

/// Where a point was at a particle's birth, between the frame before and now.
fn at_birth(cx: &StepCx, point: i32, born: f32) -> Vec3 {
    let now = cx.points.get(point as usize).position;
    let time = cx.time;
    if time.dt == 0.0 {
        return now;
    }
    let part = ((time.dt - (time.current - born)) / time.dt).max(0.0);
    let before = cx.points.previous(point as usize).position;
    std::array::from_fn(|k| (now[k] - before[k]) * part + before[k])
}

impl Path {
    /// The start, middle and end of the curve between two points (`4D1A0`).
    fn curve(&self, cx: &StepCx, [from, to]: [i32; 2], born: f32) -> [Vec3; 3] {
        let [from_offset, mid_offset, to_offset] = self.offsets;
        let start = math::add(at_birth(cx, from, born), from_offset);
        let end = math::add(at_birth(cx, to, born), to_offset);
        let mid: Vec3 = if self.mid >= 0 {
            let through = at_birth(cx, self.mid, born);
            std::array::from_fn(|k| {
                let half = (through[k] - start[k] * 0.25) - end[k] * 0.25;
                half + half
            })
        } else {
            let d = math::sub(end, start);
            let mid: Vec3 = std::array::from_fn(|k| d[k] * self.mid_point + start[k]);
            if self.bulge_control == 0 {
                // Drawn at the system's seed itself, without counting.
                let low = -self.bulge;
                std::array::from_fn(|k| ((self.bulge - low) * cx.random.drawn(k as i32) + low) + mid[k])
            } else {
                self.bent(cx, if self.bulge_control == 2 { to } else { from }, d, mid)
            }
        };
        [start, math::add(mid, mid_offset), end]
    }

    /// The middle pushed along a point's forward axis, the more the less the curve already heads that way.
    fn bent(&self, cx: &StepCx, point: i32, d: Vec3, mid: Vec3) -> Vec3 {
        let f = cx.points.get(point as usize).forward;
        let far = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
        let mut across = 0.0;
        if far > 0.000001 {
            let per = 1.0 / far;
            across = 1.0 - (((d[2] * per) * f[2] + (d[1] * per) * f[1]) + (d[0] * per) * f[0]).abs();
        }
        let long = ((f[1] * f[1] + f[2] * f[2]) + f[0] * f[0]).sqrt();
        if long <= 0.000001 {
            return mid;
        }
        let by = (far * self.bulge * across) / long;
        std::array::from_fn(|k| f[k] * by + mid[k])
    }

    /// Whether the first and last points lie apart, which only matters for looped pairs.
    fn open(&self, cx: &StepCx) -> bool {
        if !(self.pairs && self.looped) {
            return true;
        }
        let a = cx.points.get(self.start as usize).position;
        let b = cx.points.get(self.end as usize).position;
        !(0..3).all(|k| (a[k] - b[k]).abs() <= 0.001)
    }

    fn advance(&self, progress: &mut Progress, open: bool) {
        let (old, step, legs) = (progress.at, progress.step, self.legs as f32);
        let mut at = old + step;
        progress.at = at;
        if step > 0.00001 {
            if (at - legs).abs() < 0.00001 {
                (progress.at, at) = (legs, legs);
            } else if at.abs() < 0.00001 {
                (progress.at, at) = (0.0, 0.0);
            }
        }
        if !(legs < at || at < 0.0) {
            return;
        }
        let over = if step <= 0.0 { -at } else { at - legs };
        if self.looped {
            progress.at = over;
            if open && old == legs {
                progress.at = 0.0;
            }
        } else {
            progress.at = if step < 0.0 { over } else { legs - over };
            progress.step = -step;
        }
    }
}

impl Initializer for Path {
    type State = Progress;

    fn access(&self) -> Access {
        let mut writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        if self.save {
            writes |= Attribute::HITBOX_RELATIVE.set();
        }
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, progress: &mut Progress, cx: &mut StepCx, new: Range<usize>) {
        let count = self.count.collection(cx);
        if progress.count != count {
            progress.count = count;
            progress.step = 0.0;
            if count > 1.0 {
                progress.step = 1.0 / (count - 1.0);
                if self.pairs {
                    progress.step *= self.legs as f32;
                }
            }
        }
        // The engine reads the distance as if the first new particle were number 0.
        let spread = self.spread.reader(cx, 0..new.len());
        let open = self.open(cx);
        let mut curve: Option<([i32; 2], [Vec3; 3])> = None;
        let first = new.start;
        for i in new {
            let far = spread.at(cx, i - first);
            let mut t = progress.at;
            let [mut from, mut to] = [self.start, self.end];
            if self.pairs {
                let whole = math::truncate(t);
                from = from.wrapping_add(whole.wrapping_mul(self.way));
                to = from.wrapping_add(self.way);
                t -= whole as f32;
                if self.way.wrapping_mul(to.wrapping_sub(self.end)) >= 1 {
                    (t, from, to) = (1.0, self.end - self.way, self.end);
                }
            }
            // A curve is laid out anew only when its ends change, at the birth of the particle then placed.
            let [start, mid, end] = match curve {
                Some((ends, laid)) if ends == [from, to] => laid,
                _ => {
                    let born = cx.particles.float(Attribute::CREATION_TIME, i);
                    let laid = self.curve(cx, [from, to], born);
                    curve = Some(([from, to], laid));
                    laid
                }
            };
            let query = cx.random.reserve(3);
            let low = -far;
            let position: Vec3 = std::array::from_fn(|k| {
                let a = (mid[k] - start[k]) * t + start[k];
                let b = (end[k] - mid[k]) * t + mid[k];
                let jitter = (far - low) * cx.random.drawn(query.wrapping_add(k as i32)) + low;
                ((b - a) * t + a) + jitter
            });
            cx.particles.set_vector(Attribute::POSITION, i, position);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
            if self.save {
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, [t, from as f32, to as f32]);
            }
            self.advance(progress, open);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(legs: i32, looped: bool) -> Path {
        let offsets = [[0.0; 3]; 3];
        Path {
            spread: 0.0.into(),
            count: 0.0.into(),
            looped,
            pairs: false,
            save: false,
            start: 0,
            mid: -1,
            end: 1,
            way: 1,
            legs,
            bulge_control: 0,
            bulge: 0.0,
            mid_point: 0.5,
            offsets,
        }
    }

    // 15039E, 5043F
    #[test]
    fn the_end_of_the_path_turns_back_or_starts_over() {
        let walk = |looped, step, open| {
            let path = path(1, looped);
            let mut progress = Progress { at: 0.0, step, count: 0.0 };
            [(); 5].map(|()| {
                path.advance(&mut progress, open);
                progress.at
            })
        };
        assert_eq!(walk(false, 0.5, true), [0.5, 1.0, 0.5, 0.0, 0.5]);
        assert_eq!(walk(true, 0.5, true), [0.5, 1.0, 0.0, 0.5, 1.0]);
        assert_eq!(walk(true, 0.5, false), [0.5, 1.0, 0.5, 1.0, 0.5]);
        assert_eq!(walk(true, 0.0, true), [0.0; 5]);
    }
}
