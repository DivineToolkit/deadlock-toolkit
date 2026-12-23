// Emits particles at a rate that the noise moves between two ends.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_NoiseEmitter",
    list: List::Emitters,
    engine: &[0x1099E0, 0x109860, 0x109890, 0x109820, 0x109800, 0x109940, 0x1098E0, 0x103600],
    notes: &[],
    build,
};

struct NoiseStream {
    duration: f32,
    start: f32,
    abs: bool,
    invert: bool,
    /// The two ends of the rate.
    min: f32,
    max: f32,
    offset: f32,
    scale: f32,
    /// The control point whose position moves through the noise too.
    world_point: Option<usize>,
    world_scale: f32,
    offset_at: Vec3,
    /// A control point and the part of its position that scales the rate.
    scaled_by: Option<(usize, i32)>,
}

#[derive(Clone)]
struct Flow {
    /// Particles due since the start, with the fraction not born yet; it begins with one.
    due: f64,
    /// Those taken out of it, also when there was no room for them.
    taken: i32,
    /// The time of the last restart, added to the start.
    offset: f32,
    stopped: bool,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow { due: 1.0, taken: 0, offset: 0.0, stopped: false }
    }
}

fn point(n: i32) -> usize {
    n.clamp(0, 63) as usize
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let duration = b.float("m_flEmissionDuration")?.max(0.0);
    let start = b.float("m_flStartTime")?;
    // From version 2 on the engine sets it to 0.
    let scale = b.float("m_flEmissionScale")?;
    let old = b.definition().behavior_version < 2;
    b.expect("m_flEmissionScale", !old || scale <= 0.0);
    let scale_point = b.int("m_nScaleControlPoint")?;
    let scale_field = b.int("m_nScaleControlPointField")?;
    let world_point = b.int("m_nWorldNoisePoint")?;
    // The engine also moves through the noise with the clock of the machine.
    let world_time = b.float("m_flWorldTimeScale")?;
    b.expect("m_flWorldTimeScale", world_time == 0.0);
    Ok(Built::emitter(NoiseStream {
        duration,
        start,
        abs: b.bool("m_bAbsVal")?,
        invert: b.bool("m_bAbsValInv")?,
        min: b.float("m_flOutputMin")?,
        max: b.float("m_flOutputMax")?,
        offset: b.float("m_flOffset")?,
        scale: b.float("m_flNoiseScale")?,
        world_point: (world_point != -1).then(|| point(world_point)),
        world_scale: b.float("m_flWorldNoiseScale")?,
        offset_at: b.vector("m_vecOffsetLoc")?,
        scaled_by: (scale_point >= 0 && scale_field != -1).then(|| (point(scale_point), scale_field)),
    }))
}

/// A control point's position at the end of the step, as the engine interpolates it.
fn place(cx: &StepCx, point: usize) -> Vec3 {
    let now = cx.points.get(point).position;
    if cx.time.dt == 0.0 {
        return now;
    }
    let before = cx.points.previous(point).position;
    std::array::from_fn(|k| (now[k] - before[k]) + before[k])
}

impl NoiseStream {
    /// Where the noise is looked at, with the point's position when there is one.
    fn looks_at(&self, time: f32, position: Option<Vec3>) -> Vec3 {
        let t = (self.offset + time) * self.scale;
        position.map_or([t; 3], |p| std::array::from_fn(|k| (p[k] + self.offset_at[k]) * self.world_scale + t))
    }

    /// Particles a second for a noise number.
    fn rate(&self, noise: f32) -> f32 {
        let mut n = if self.abs { noise.abs() } else { noise };
        if self.invert {
            n = 1.0 - n;
        }
        let share = if self.abs { 1.0 } else { 0.5 };
        let range = self.max - self.min;
        (n * (range * share) + ((1.0 - share) * range + self.min)).clamp(0.0, 2_147_483_600.0)
    }

    fn over(&self, flow: &Flow, time: &Time) -> bool {
        self.duration != 0.0 && time.current - time.dt > self.start + flow.offset + self.duration
    }
}

/// The new particles due for `by` more.
fn births(due: &mut f64, taken: &mut i32, by: f32) -> i32 {
    *due += f64::from(by);
    let n = (due.floor() as i64 as i32).wrapping_sub(*taken).max(0);
    *taken = taken.wrapping_add(n);
    n
}

impl Emitter for NoiseStream {
    type State = Flow;

    fn access(&self) -> Access {
        Access { writes: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn emit(&self, flow: &mut Flow, cx: &mut StepCx, strength: f32) -> Range<usize> {
        let none = cx.particles.len()..cx.particles.len();
        let position = self.world_point.map(|p| place(cx, p));
        let mut rate = self.rate(noise::value(self.looks_at(cx.time.current, position))) * strength;
        if let Some((point, field)) = self.scaled_by {
            let part = usize::try_from(field).ok().and_then(|f| place(cx, point).get(f).copied());
            rate *= part.unwrap_or(0.0).max(0.0);
        }
        let begin = flow.offset + self.start;
        if rate == 0.0 || flow.stopped || self.over(flow, &cx.time) || begin > cx.time.current {
            return none;
        }
        let (mut from, mut to) = (cx.time.current - cx.time.dt, cx.time.current);
        if self.duration != 0.0 {
            from = from.max(begin);
            to = to.min(self.duration + begin);
        }
        let n = births(&mut flow.due, &mut flow.taken, (to - from) * rate);
        let n = usize::try_from(n).unwrap_or(0).min(cx.particles.capacity() - cx.particles.len());
        if n == 0 {
            return none;
        }
        let step = (to - from) / n as f32;
        let mut born = step + from;
        let new = cx.create(n, born);
        for i in new.clone() {
            let at = born.min(to);
            cx.particles.set_float(Attribute::CREATION_TIME, i, at);
            born = at + step;
        }
        new
    }

    fn finished(&self, flow: &Flow, time: &Time, faded: bool) -> bool {
        flow.stopped || faded || self.over(flow, time)
    }

    fn restart(&self, flow: &mut Flow, cx: &mut StepCx) {
        if self.duration != 0.0 {
            *flow = Flow { offset: cx.time.current, stopped: flow.stopped, ..Flow::default() };
        }
    }

    fn stop(&self, flow: &mut Flow, _cx: &mut StepCx, stop: &Stop) {
        if !stop.infinite_only || self.duration == 0.0 {
            flow.stopped = true;
        }
    }

    fn start(&self, flow: &mut Flow, cx: &mut StepCx, infinite_only: bool) {
        if !infinite_only || self.duration == 0.0 {
            flow.stopped = false;
            self.skipped(flow, cx, cx.time.current);
        }
    }

    fn skipped(&self, flow: &mut Flow, _: &mut StepCx, to: f32) {
        if self.start + flow.offset < to {
            (flow.due, flow.taken) = (1.0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(abs: bool, invert: bool) -> NoiseStream {
        NoiseStream {
            duration: 0.0,
            start: 0.0,
            abs,
            invert,
            min: 10.0,
            max: 30.0,
            offset: 1.0,
            scale: 2.0,
            world_point: None,
            world_scale: 0.5,
            offset_at: [1.0, 2.0, 3.0],
            scaled_by: None,
        }
    }

    // 109BD0 to 109C68: without a point all three axes are the time.
    #[test]
    fn the_point_moves_through_the_noise() {
        assert_eq!(stream(false, false).looks_at(2.0, None), [6.0; 3]);
        assert_eq!(stream(false, false).looks_at(2.0, Some([3.0, 4.0, 5.0])), [8.0, 9.0, 10.0]);
    }

    // 109C80 to 109CF3
    #[test]
    fn the_noise_spans_the_rate() {
        let s = stream(false, false);
        assert_eq!([s.rate(-1.0), s.rate(0.0), s.rate(1.0)], [10.0, 20.0, 30.0]);
        assert_eq!(stream(true, false).rate(-0.5), 20.0);
        assert_eq!(stream(true, true).rate(0.25), 25.0);
        // Below 0 there is no rate.
        assert_eq!(NoiseStream { min: -30.0, max: -10.0, ..stream(false, false) }.rate(0.0), 0.0);
    }

    // 109E20 to 109E73: one is due before any time has passed.
    #[test]
    fn whole_particles_are_taken_from_what_is_due() {
        let mut flow = Flow::default();
        assert_eq!(births(&mut flow.due, &mut flow.taken, 0.5), 1);
        assert_eq!(births(&mut flow.due, &mut flow.taken, 0.25), 0);
        assert_eq!(births(&mut flow.due, &mut flow.taken, 0.5), 1);
        assert_eq!((flow.due, flow.taken), (2.25, 2));
    }
}
