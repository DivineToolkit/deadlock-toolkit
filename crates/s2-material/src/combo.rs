//! Which programs of a shader the engine picks for a material's features, as numbers, and the number it sorts by.

use crate::shader::{Combo, ComboSource, Rule, ShaderInfo};

/// The engine's own limit (`A5E80`).
const ROUNDS: usize = 100;

/// The numbers of a choice of features, and of the vertex and the pixel program that go with it: for each combo its value,
/// counted from its least one, times its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct ComboIds {
    pub features: u64,
    pub vs: u64,
    pub ps: u64,
}

impl ComboIds {
    /// Numbers read elsewhere, as off the running game. [`ShaderInfo::combo_ids`] works them out.
    pub fn new(features: u64, vs: u64, ps: u64) -> Self {
        Self { features, vs, ps }
    }

    /// What the particle system sorts its waiting sprites and trails by, the least drawn first, where they are equally deep in
    /// their effects: 48 bits of the material's number (`14AB0` and `B790` of `materialsystem2.dll`, `2D12D0` and `54EA0` of
    /// `particles.dll`).
    ///
    /// `shaders_before` is how many shaders the game had loaded before this one. No file says it, so it is the
    /// caller's to give. The game's build 6916 showed 6 for `spritecard.vfx`: measured on pictures of it, the same in four
    /// starts. An update of the game may change that.
    pub fn sort_key(self, shaders_before: u64) -> u64 {
        let all = [self.features, self.vs, self.ps].into_iter().fold(mixed(shaders_before.wrapping_add(1)), |h, id| {
            let more = mixed(id).wrapping_add(h << 6).wrapping_add(h >> 2).wrapping_add(0x9E37_79B9_7F4A_7C15);
            more ^ h
        });
        all & 0xFFFF_FFFF_FFFF
    }
}

fn mixed(x: u64) -> u64 {
    let x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Names with their values, those that a rule of the list may turn off first.
struct Values<'v>(Vec<(&'v str, u64)>, &'v [(&'v str, u64)]);

impl Values<'_> {
    fn is_set(&self, name: &str, value: Option<u64>) -> bool {
        let found = self.0.iter().chain(self.1).find(|(n, _)| *n == name).map_or(0, |(_, v)| *v);
        value.map_or(found != 0, |v| v == found)
    }

    /// Whether that changed anything as the engine sees it, which does not look at the value before.
    fn turn_off(&mut self, name: &str) -> bool {
        self.0.iter_mut().find(|(n, _)| *n == name).map(|(_, v)| *v = 0).is_some()
    }

    fn apply(&mut self, rule: &Rule) -> bool {
        let least = rule.extra.first().map_or(0, |n| usize::try_from(*n).unwrap_or(0));
        let mut named = rule.features.iter().zip(&rule.values);
        match rule.rule.as_str() {
            "VFX_RULE_ALLOW_NUM" => {
                let (mut on, mut changed) = (0, false);
                for (name, value) in named {
                    if !self.is_set(name, *value) {
                        continue;
                    }
                    if on < least {
                        on += 1;
                    } else {
                        changed |= self.turn_off(name);
                    }
                }
                changed
            }
            "VFX_RULE_REQUIRES" | "VFX_RULE_CHILD_OF" => {
                let Some((first, value)) = named.next() else { return false };
                self.is_set(first, *value) && named.filter(|(name, value)| self.is_set(name, **value)).count() < least && self.turn_off(first)
            }
            _ => false,
        }
    }

    fn settle<'r>(&mut self, rules: impl Iterator<Item = &'r Rule> + Clone) {
        for _ in 0..ROUNDS {
            // Every rule runs in each round.
            let mut changed = false;
            for rule in rules.clone() {
                changed |= self.apply(rule);
            }
            if !changed {
                break;
            }
        }
    }
}

impl ShaderInfo {
    /// The features as the engine uses them when a material sets these: each held to its range and 0 when not named, and then
    /// without what the shader's rules turn off (`145E0`, `A6060`, `A5E80`). One for each of
    /// [`features`](ShaderInfo::features), in their order.
    ///
    /// Any material goes through this, also one made while the game runs (`FF00`, `14AB0`).
    pub fn settled(&self, set: &[(&str, u64)]) -> Vec<(&str, u64)> {
        let value = |name: &str| set.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or(0, |(_, v)| *v);
        let mut values = Values(self.features.iter().map(|f| (f.name.as_str(), value(&f.name).min(f.max).max(f.min))).collect(), &[]);
        values.settle(self.rules.iter());
        values.0
    }

    /// Which programs the engine picks in a mode, as `Forward`, for a material that sets these features (`13F50`, `C8DA0`).
    ///
    /// `None` when the shader has no such mode, when a combo goes by the settings of the game, or when it has other programs
    /// than one for vertices and one for pixels, which would count too.
    pub fn combo_ids(&self, mode: &str, set: &[(&str, u64)]) -> Option<ComboIds> {
        let mode = self.modes.iter().find(|m| m.name == mode)?;
        let features = self.settled(set);
        if self.programs.iter().any(|p| p != "vs" && p != "ps") {
            return None;
        }
        let of = |program: &str| -> Option<u64> {
            self.programs.iter().find(|p| *p == program)?;
            let combos: Vec<&Combo> = self.combos.iter().filter(|c| c.program == program).collect();
            let feature = |name: &str| features.iter().find(|(n, _)| *n == name).map_or(0, |(_, v)| *v);
            let mut values = Values(Vec::with_capacity(combos.len()), &features);
            for c in &combos {
                let value = match &c.source {
                    ComboSource::Mode => mode.settings.iter().find(|(n, _)| *n == c.name).map_or(0, |(_, v)| *v),
                    ComboSource::Feature(f) => feature(f),
                    ComboSource::Equals(f, v) => u64::from(feature(f) == *v),
                    ComboSource::Differs(f, v) => u64::from(feature(f) != *v),
                    ComboSource::Engine(_) => return None,
                };
                values.0.push((&c.name, value.max(c.min).min(c.max)));
            }
            values.settle(self.program_rules.iter().filter(|(p, _)| p == program).map(|(_, r)| r));
            Some(combos.iter().zip(&values.0).map(|(c, (_, v))| v.saturating_sub(c.min).wrapping_mul(c.place)).fold(0, u64::wrapping_add))
        };
        let own = self.features.iter().zip(&features).map(|(f, (_, v))| v.saturating_sub(f.min).wrapping_mul(f.place)).fold(0, u64::wrapping_add);
        Some(ComboIds { features: own, vs: of("vs")?, ps: of("ps")? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What the renderer of an effect has with these numbers, for a game that loads the shader first.
    #[test]
    fn the_key_is_the_engine_s() {
        let of = |[features, vs, ps]: [u64; 3], before| ComboIds { features, vs, ps }.sort_key(before);
        assert_eq!(of([0, 0, 0], 0), 0x66d8_16a4_e9f6);
        assert_eq!(of([8, 128, 256], 0), 0x5d21_c6bc_19e5);
        assert_eq!(of([10, 136, 264], 0), 0xb8a5_6e91_c312);
        assert_eq!(of([16, 256, 512], 0), 0xf4f3_ad4d_1b30);
    }

    // The order in which the running game drew nine kinds of sprites, equally deep (build 6916).
    #[test]
    fn the_order_is_the_one_the_game_showed() {
        let mut kinds = [
            ("S0", ComboIds::new(0, 0, 0)),
            ("S1", ComboIds::new(8, 128, 256)),
            ("S2", ComboIds::new(16, 256, 512)),
            ("T0", ComboIds::new(1, 4, 4)),
            ("T1", ComboIds::new(9, 132, 260)),
            ("T2", ComboIds::new(17, 260, 516)),
            ("S0n", ComboIds::new(2, 8, 8)),
            ("S1n", ComboIds::new(10, 136, 264)),
            ("noz", ComboIds::new(160, 0, 0)),
        ];
        kinds.sort_by_key(|(_, ids)| ids.sort_key(6));
        assert_eq!(kinds.map(|(name, _)| name), ["S1n", "T0", "S2", "S1", "T2", "S0", "T1", "noz", "S0n"]);
    }

    fn rule(kind: &str, least: i64, named: &[(&str, Option<u64>)]) -> Rule {
        Rule {
            rule: kind.to_owned(),
            features: named.iter().map(|(n, _)| (*n).to_owned()).collect(),
            values: named.iter().map(|(_, v)| *v).collect(),
            extra: vec![least],
            message: String::new(),
        }
    }

    #[test]
    fn rules_turn_off_in_their_order_until_nothing_changes() {
        let after = |rules: &[Rule], set: &[(&'static str, u64)]| {
            let mut values = Values(set.to_vec(), &[("other", 1)]);
            values.settle(rules.iter());
            values.0.iter().map(|(_, v)| *v).collect::<Vec<_>>()
        };
        let one = rule("VFX_RULE_ALLOW_NUM", 1, &[("b", None), ("a", None), ("c", None)]);
        assert_eq!(after(std::slice::from_ref(&one), &[("a", 1), ("b", 0), ("c", 1)]), [1, 0, 0], "the first named stays");
        assert_eq!(after(std::slice::from_ref(&one), &[("a", 1), ("b", 2), ("c", 1)]), [0, 2, 0]);
        // What a later rule turns off has already turned others off.
        let needs = rule("VFX_RULE_REQUIRES", 1, &[("b", None), ("d", None)]);
        assert_eq!(after(&[one.clone(), needs.clone()], &[("a", 1), ("b", 1), ("c", 0), ("d", 0)]), [0, 0, 0, 0]);
        assert_eq!(after(&[needs.clone(), one], &[("a", 1), ("b", 1), ("c", 0), ("d", 0)]), [1, 0, 0, 0]);
        // An earlier rule runs again after a later one.
        let first = rule("VFX_RULE_REQUIRES", 1, &[("a", None), ("b", None)]);
        assert_eq!(after(&[first, needs], &[("a", 1), ("b", 1), ("d", 0)]), [0, 0, 0]);
        // A value of 0 asks for a feature that is off.
        let without = rule("VFX_RULE_REQUIRES", 1, &[("a", None), ("b", Some(0))]);
        assert_eq!(after(std::slice::from_ref(&without), &[("a", 1), ("b", 0)]), [1, 0]);
        assert_eq!(after(&[without], &[("a", 1), ("b", 2)]), [0, 2]);
        // Values of another kind count and are left alone.
        assert_eq!(after(&[rule("VFX_RULE_ALLOW_NUM", 1, &[("a", None), ("other", None)])], &[("a", 1)]), [1]);
        assert_eq!(after(&[rule("VFX_RULE_ALLOW_NUM", 1, &[("other", None), ("a", None)])], &[("a", 1)]), [0]);
    }
}
