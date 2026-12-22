// Turns particles at a fixed rate, which can die down over their life.
use s2_particle_sim::op::prelude::*;

const TURN: f32 = std::f32::consts::TAU;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_Spin",
    list: List::Operators,
    engine: &[0x1DB120, 0x1DB160],
    notes: &[Note::Rounding("the game divides by the time the spin stops at with the processor's approximate reciprocal")],
    build,
};

struct Spin {
    /// Radians from here on.
    rate: f32,
    least: f32,
    /// The part of the life after which the spin has died down; 0 for never.
    stop: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // The constructor leaves all three at 0.
    let (rate, least) = (b.int_or("m_nSpinRateDegrees", 0)?, b.int_or("m_nSpinRateMinDegrees", 0)?);
    Ok(Built::operator(Spin::new(rate, least, b.float_or("m_fSpinRateStopTime", 0.0)?)))
}

/// What one step does to every particle.
#[derive(Debug, Clone, Copy)]
struct Step {
    rate: f32,
    turn: f32,
    least: f32,
}

impl Spin {
    // `1DB120`
    fn new(rate: i32, least: i32, stop: f32) -> Spin {
        let radians = |v: i32| v as f32 * 0.017453292;
        Spin { rate: radians(rate), least: radians(least), stop }
    }

    /// The engine takes the radians for turns per second, so the rate in the file is a whole circle times as fast.
    fn step(&self, dt: f32, strength: f32) -> Option<Step> {
        let rate = strength * self.rate;
        if rate == 0.0 {
            return None;
        }
        let mut turn = ((rate + rate) * std::f32::consts::PI).abs() * dt;
        // Only a spin that never stops drops the whole circles.
        if self.stop == 0.0 {
            turn %= TURN;
        }
        let turn = if rate < 0.0 { -turn } else { turn };
        let least = ((self.least + self.least) * std::f32::consts::PI) * dt;
        Some(Step { rate, turn, least })
    }

    /// The rotation after the step; `wrap` takes one circle off an angle past one.
    fn turned(&self, step: Step, rotation: f32, age: f32, life: f32, wrap: bool, r: Reciprocal) -> f32 {
        let per_stop = if self.stop == 0.0 {
            0.0
        } else {
            let at = life * self.stop;
            r.of(if at.abs() < f32::MIN_POSITIVE { f32::EPSILON } else { at })
        };
        let left = 1.0 - age * per_stop;
        let turn = if left > 0.0 { left } else { 0.0 } * step.turn;
        // The least rate takes over once the spin is slower than it.
        let slower = if step.rate < 0.0 { step.least <= turn } else { turn <= step.least };
        let v = if slower { step.least } else { turn } + rotation;
        match wrap {
            true if v >= TURN => v - TURN,
            true if v <= -TURN => v + TURN,
            _ => v,
        }
    }
}

impl Operator for Spin {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(),
            writes: if self.rate == 0.0 { Default::default() } else { Attribute::ROTATION.set() },
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let Some(step) = self.step(cx.time.dt, strength) else { return };
        // A step drawn between two keeps the angle whole.
        let wrap = !cx.ran_past_frame();
        for i in 0..cx.particles.lanes() {
            let life = cx.particles.float(Attribute::LIFETIME, i);
            let v = self.turned(step, cx.particles.float(Attribute::ROTATION, i), cx.age(i), life, wrap, cx.reciprocal);
            cx.particles.set_float(Attribute::ROTATION, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;

    fn once(spin: &Spin, rotation: f32, age: f32, life: f32, dt: f32) -> f32 {
        spin.turned(spin.step(dt, 1.0).unwrap(), rotation, age, life, true, R)
    }

    // 1DB219: 90 degrees per second in the file turn pi squared radians.
    #[test]
    fn the_rate_is_taken_as_turns() {
        let pi = std::f32::consts::PI;
        assert!((once(&Spin::new(90, 0, 0.0), 1.0, 0.5, 2.0, 0.1) - (1.0 + pi * pi * 0.1)).abs() < 1e-6);
        assert!((once(&Spin::new(-90, 0, 0.0), 1.0, 0.5, 2.0, 0.1) - (1.0 - pi * pi * 0.1)).abs() < 1e-6);
        // Whole circles of a step fall away: pi squared is one and a bit.
        assert!((once(&Spin::new(90, 0, 0.0), 0.0, 0.5, 2.0, 1.0) - (pi * pi - 2.0 * pi)).abs() < 1e-5);
    }

    // 1DB3BF
    #[test]
    fn one_circle_is_taken_off() {
        let spin = Spin::new(90, 0, 0.0);
        let turn = spin.step(0.1, 1.0).unwrap().turn;
        assert_eq!(once(&spin, 6.0, 0.5, 2.0, 0.1), 6.0 + turn - TURN);
        assert_eq!(once(&spin, -10.0, 0.5, 2.0, 0.1), -10.0 + turn + TURN);
        assert_eq!(spin.turned(spin.step(0.1, 1.0).unwrap(), 20.0, 0.5, 2.0, false, R), 20.0 + turn);
    }

    // 1DB356
    #[test]
    fn it_dies_down_to_the_least_rate() {
        let spin = Spin::new(90, 30, 0.5);
        let step = spin.step(0.1, 1.0).unwrap();
        // Stops at half of a life of 2.
        assert_eq!(spin.turned(step, 0.0, 0.5, 2.0, true, R), 0.5 * step.turn);
        assert_eq!([spin.turned(step, 0.0, 0.9, 2.0, true, R), spin.turned(step, 0.0, 3.0, 2.0, true, R)], [step.least; 2]);
        let back = Spin::new(-90, -30, 0.5);
        let step = back.step(0.1, 1.0).unwrap();
        assert_eq!([back.turned(step, 0.0, 0.5, 2.0, true, R), back.turned(step, 0.0, 3.0, 2.0, true, R)], [0.5 * step.turn, step.least]);
        assert!(step.turn < 0.0 && step.least < 0.0);
    }

    #[test]
    fn no_rate_and_no_life() {
        assert!(Spin::new(0, 30, 0.0).step(0.1, 1.0).is_none() && Spin::new(90, 0, 0.0).step(0.1, 0.0).is_none());
        // A life of 0 has stopped already.
        let spin = Spin::new(90, 0, 0.5);
        assert_eq!(spin.turned(spin.step(0.1, 1.0).unwrap(), 1.0, 0.1, 0.0, true, R), 1.0);
    }
}
