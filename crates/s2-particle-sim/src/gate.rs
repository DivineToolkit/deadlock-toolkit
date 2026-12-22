//! When a function runs, and how strongly.

use s2_particle::schema::schema;

use crate::op::{Build, BuildError};
use crate::value::{FloatValue, Now, Scope};

/// The fields every function has (`3F560`, `3F420`).
#[derive(Debug, Clone)]
pub(crate) struct Gate {
    strength: FloatValue,
    disabled: bool,
    /// Runs only after the effect was told to stop, or only in the editor.
    never: bool,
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
            never: false,
            fade_in: [0.0; 2],
            fade_out: [0.0; 2],
            oscillate: 0.0,
            offset: (0, [0.0; 2]),
            scale: (0, [1.0; 2]),
        }
    }

    pub(crate) fn read(b: &mut Build<'_>) -> Result<Gate, BuildError> {
        // The engine registers the strength before the class's own inputs.
        let strength = b.float_input("m_flOpStrength")?;
        let names: Vec<&str> = schema().class("CParticleFunction").into_iter().flat_map(|c| c.fields).map(|f| f.name).collect();
        let gate = Gate {
            strength,
            disabled: b.bool("m_bDisableOperator")?,
            never: b.choice("m_nOpEndCapState")? == 1 || b.choice("m_nToolsState")? == 0,
            fade_in: [b.float("m_flOpStartFadeInTime")?, b.float("m_flOpEndFadeInTime")?],
            fade_out: [b.float("m_flOpStartFadeOutTime")?, b.float("m_flOpEndFadeOutTime")?],
            oscillate: b.float("m_flOpFadeOscillatePeriod")?,
            offset: (b.int("m_nOpTimeOffsetSeed")?, [b.float("m_flOpTimeOffsetMin")?, b.float("m_flOpTimeOffsetMax")?]),
            scale: (b.int("m_nOpTimeScaleSeed")?, [b.float("m_flOpTimeScaleMin")?, b.float("m_flOpTimeScaleMax")?]),
        };
        // `m_bNormalizeToStopTime` counts from the stop, and nothing here stops.
        b.ignore(&names);
        Ok(gate)
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// The strength to run with; `None` when the function does not run now.
    pub(crate) fn strength(&self, cx: &mut impl Scope) -> Option<f32> {
        if self.disabled || self.never {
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
        let mut t = time.current.max(0.0);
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
