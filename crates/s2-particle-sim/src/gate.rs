//! When a function runs, and how strongly.

use s2_particle::schema::schema;

use crate::op::{Build, BuildError};
use crate::value::{FloatValue, Now, Scope};

/// The fields every function has (`3F560`, `3F420`).
#[derive(Debug, Clone)]
pub(crate) struct Gate {
    strength: FloatValue,
    disabled: bool,
    /// Runs only in the editor.
    tools_only: bool,
    /// Runs only in the endcap, or only before it.
    endcap: Option<bool>,
    /// Whether the clock of one that runs in the endcap starts with it.
    from_stop: bool,
    fade_in: [f32; 2],
    fade_out: [f32; 2],
    oscillate: f32,
    offset: (i32, [f32; 2]),
    scale: (i32, [f32; 2]),
}

impl Gate {
    /// Of a function whose own fields cannot be read.
    pub(crate) fn open(disabled: bool) -> Gate {
        Gate {
            strength: 1.0.into(),
            disabled,
            tools_only: false,
            endcap: None,
            from_stop: false,
            fade_in: [0.0; 2],
            fade_out: [0.0; 2],
            oscillate: 0.0,
            offset: (0, [0.0; 2]),
            scale: (0, [1.0; 2]),
        }
    }

    pub(crate) fn read(b: &mut Build<'_>) -> Result<Gate, BuildError> {
        let strength = b.float_input("m_flOpStrength")?;
        let names: Vec<&str> = schema().class("CParticleFunction").into_iter().flat_map(|c| c.fields).map(|f| f.name).collect();
        let gate = Gate {
            strength,
            disabled: b.bool("m_bDisableOperator")?,
            tools_only: b.choice("m_nToolsState")? == 0,
            endcap: Some(b.choice("m_nOpEndCapState")?).filter(|state| *state != -1).map(|state| state == 1),
            from_stop: b.bool("m_bNormalizeToStopTime")?,
            fade_in: [b.float("m_flOpStartFadeInTime")?, b.float("m_flOpEndFadeInTime")?],
            fade_out: [b.float("m_flOpStartFadeOutTime")?, b.float("m_flOpEndFadeOutTime")?],
            oscillate: b.float("m_flOpFadeOscillatePeriod")?,
            offset: (b.int("m_nOpTimeOffsetSeed")?, [b.float("m_flOpTimeOffsetMin")?, b.float("m_flOpTimeOffsetMax")?]),
            scale: (b.int("m_nOpTimeScaleSeed")?, [b.float("m_flOpTimeScaleMin")?, b.float("m_flOpTimeScaleMax")?]),
        };
        b.ignore(&names);
        Ok(gate)
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub(crate) fn is_endcap_only(&self) -> bool {
        self.endcap == Some(true)
    }

    /// Whether it runs in every step from the first one on, whatever happens.
    pub(crate) fn is_always_on(&self) -> bool {
        let never_fades = self.fade_in[0] <= 0.0 && self.fade_out[1] <= 0.0 && self.oscillate <= 0.0 && self.offset.0 == 0 && self.scale.0 == 0;
        !self.disabled && !self.tools_only && self.endcap.is_none() && never_fades && self.strength.literal().is_some_and(|s| s > 0.0)
    }

    /// The strength to run with; `None` when the function does not run now. It switches at the stop without a fade.
    pub(crate) fn strength(&self, cx: &mut impl Scope) -> Option<f32> {
        if self.disabled || self.tools_only || self.endcap.is_some_and(|on| on != cx.now().time.in_endcap) {
            return None;
        }
        let strength = self.strength.collection(cx).max(0.0) * self.fade(self.clock(cx.now()));
        (strength > 0.0).then_some(strength)
    }

    /// Whether its fade out has ended for good, as an emitter asks (`107730`).
    pub(crate) fn has_faded(&self, now: Now<'_>) -> bool {
        self.oscillate == 0.0 && self.fade_out[1] > 0.0 && self.clock(now) > self.fade_out[1]
    }

    fn clock(&self, Now { time, random, .. }: Now<'_>) -> f32 {
        if self.oscillate > 0.0 {
            return ((1.0 / self.oscillate) * time.current) % 1.0;
        }
        let pick = |seed: i32, [min, max]: [f32; 2]| (max - min) * random.at(random.seed().wrapping_add(seed)) + min;
        let mut t = (time.current - time.restarted).max(0.0);
        if self.from_stop && self.is_endcap_only() {
            t = (t - time.endcap_start).max(0.0);
        }
        if self.offset.0 != 0 {
            t = (t + pick(self.offset.0, self.offset.1)).max(0.0);
        }
        let start = self.fade_in[0];
        if self.scale.0 != 0 && t > start {
            t = (1.0 / pick(self.scale.0, self.scale.1).max(1e-4)) * (t - start) + start;
        }
        t
    }

    fn fade(&self, t: f32) -> f32 {
        let [start, full, falling, end]: [f32; 4] = {
            let start = self.fade_in[0];
            let full = self.fade_in[1].max(start);
            let falling = self.fade_out[0].max(full);
            [start, full, falling, self.fade_out[1].max(falling)]
        };
        if start > t || self.fade_out[1] > 0.0 && t > self.fade_out[1] {
            return 0.0;
        }
        let mut fade = 1.0_f32;
        if full > t && full > start {
            fade = fade.min((t - start) / (full - start));
        }
        if t > falling && end > falling {
            fade = fade.min((t - end) / (falling - end));
        }
        fade
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::point::ControlPoints;
    use crate::random::Random;
    use crate::step::Time;
    use crate::store::{Cell, Masks, Particles};
    use crate::tables::Tables;
    use crate::value::Span;

    struct At {
        particles: Particles,
        points: ControlPoints,
        time: Time,
        random: Random,
    }

    impl Scope for At {
        fn now(&self) -> Now<'_> {
            Now { particles: &self.particles, points: &self.points, time: &self.time, random: &self.random, span: Span::default() }
        }

        fn random(&mut self) -> &mut Random {
            &mut self.random
        }
    }

    fn at(current: f32, endcap: Option<f32>) -> At {
        At {
            particles: Particles::new(1, Masks::default(), |_| Cell::Float(0.0)),
            points: ControlPoints::default(),
            time: Time { current, in_endcap: endcap.is_some(), endcap_start: endcap.unwrap_or(0.0), ..Time::default() },
            random: Random::new(Arc::new(Tables::substitute()), 1),
        }
    }

    // 3F604
    #[test]
    fn the_endcap_switches_functions_on_and_off() {
        let runs = |endcap, stopped: Option<f32>| Gate { endcap, ..Gate::open(false) }.strength(&mut at(3.0, stopped));
        assert_eq!([None, Some(false), Some(true)].map(|e| runs(e, None)), [Some(1.0), Some(1.0), None]);
        assert_eq!([None, Some(false), Some(true)].map(|e| runs(e, Some(2.25))), [Some(1.0), None, Some(1.0)]);
        // A stop that does not start the clock switches them all the same.
        assert_eq!([None, Some(false), Some(true)].map(|e| runs(e, Some(0.0))), [Some(1.0), None, Some(1.0)]);
    }

    // The engine's own clock (3F420), run outside the game.
    #[test]
    fn a_clock_can_start_with_the_endcap() {
        let clock = |endcap, from_stop, current| Gate { endcap, from_stop, ..Gate::open(false) }.clock(at(current, Some(2.25)).now());
        assert_eq!(clock(Some(true), true, 3.0), 0.75);
        assert_eq!([clock(Some(true), false, 3.0), clock(None, true, 3.0), clock(Some(false), true, 3.0)], [3.0; 3]);
        assert_eq!(clock(Some(true), true, 2.0), 0.0);
    }

    #[test]
    fn only_a_clock_from_the_stop_fades_the_endcap_in() {
        let strength = |from_stop| Gate { endcap: Some(true), from_stop, fade_in: [0.0, 1.0], ..Gate::open(false) }.strength(&mut at(3.0, Some(2.25)));
        assert_eq!([strength(true), strength(false)], [Some(0.75), Some(1.0)]);
    }
}
