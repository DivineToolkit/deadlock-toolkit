//! Facts about the shipped game that change with patches: paths, templates, donors and key names.
//!
//! One TOML entry per range of builds, embedded and parsed once. A patch that moves something is a
//! new entry, not a code change.

use std::sync::OnceLock;

use serde::Deserialize;

/// Everything the tools rely on for one range of game builds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct GameData {
    pub builds: BuildRange,
    pub paths: Paths,
    pub keys: Keys,
}

/// The Steam builds an entry was checked against, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct BuildRange {
    pub first: u64,
    pub last: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Paths {
    pub install: Install,
    pub particles: Particles,
    pub physics: Physics,
    pub animation: Animation,
    pub materials: Materials,
    pub panorama: Panorama,
    pub scripts: Scripts,
    pub localization: Localization,
    pub voice: Voice,
}

/// Names in the install folder, outside the archives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Install {
    /// The game's process, as the task list names it.
    pub exe: String,
    /// The search path file in `game/citadel`.
    pub gameinfo: String,
    /// The search path that mounts `citadel/addons`.
    pub addons_line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Particles {
    /// Ability effects, where a color over life operator can be copied from.
    pub abilities: String,
    /// The effect whose color over life operator is copied first.
    pub heat_template: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Physics {
    /// Models whose physics shows how the game stores every kind of list.
    pub donors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Animation {
    /// The folder of the animation graphs.
    pub graphs: String,
    /// Each hero's main graph starts with this.
    pub hero_graph: String,
    /// In the name of the graphs the hero select screen plays.
    pub menu_graph: String,
    /// The folder of a model's clips, next to the model.
    pub clips: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Materials {
    /// The engine's default textures, which a material only falls back to.
    pub defaults: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Panorama {
    /// Where `file://{images}/` points.
    pub images: String,
    pub styles: String,
    /// The style sheet that names each hero's background.
    pub hero_background: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Scripts {
    pub heroes: String,
    pub abilities: String,
}

/// Text files that are loose in `game/citadel`, not in the archives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Localization {
    /// The folder of the hero name files, one per language.
    pub hero_names: String,
    pub hero_names_english: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Voice {
    /// The folder of the voice sound events.
    pub events: String,
    /// The start of a hero's own sound event file name.
    pub hero_events: String,
    /// The folder of the voice sounds.
    pub sounds: String,
}

/// Field and parameter names, by use.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Keys {
    pub material: MaterialKeys,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct MaterialKeys {
    /// The list of a material's textures.
    pub textures: String,
    /// A texture's parameter name.
    pub name: String,
    /// A texture's path.
    pub value: String,
    /// The start of every color texture's name.
    pub color: String,
    /// The second color texture the toon shader samples.
    pub transmissive_color: String,
    /// The texture that masks the toon outline.
    pub outline_mask: String,
}

impl GameData {
    pub fn covers(&self, build: u64) -> bool {
        (self.builds.first..=self.builds.last).contains(&build)
    }
}

const ENTRIES: &[&str] = &[include_str!("../data/27334807.toml")];

#[expect(clippy::expect_used, reason = "the embedded entries are parsed by a test")]
fn entries() -> &'static [GameData] {
    static ALL: OnceLock<Vec<GameData>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<GameData> = ENTRIES.iter().map(|t| toml::from_str(t).expect("an embedded entry parses")).collect();
        all.sort_by_key(|e| e.builds.first);
        all
    })
}

/// The entry for the newest builds.
#[expect(clippy::expect_used, reason = "ENTRIES is not empty")]
pub fn newest() -> &'static GameData {
    entries().last().expect("at least one entry")
}

/// The entry that covers `build`, else the newest.
pub fn for_build(build: u64) -> &'static GameData {
    entries().iter().find(|e| e.covers(build)).unwrap_or_else(newest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_parses_and_ranges_do_not_overlap() {
        let all: Vec<GameData> = ENTRIES.iter().map(|t| toml::from_str(t).unwrap()).collect();
        assert_eq!(all.len(), entries().len());
        for e in entries() {
            assert!(e.builds.first <= e.builds.last, "{:?}", e.builds);
        }
        for w in entries().windows(2) {
            assert!(w[0].builds.last < w[1].builds.first, "{:?} and {:?}", w[0].builds, w[1].builds);
        }
    }

    #[test]
    fn a_build_gets_its_entry_else_the_newest() {
        let n = newest();
        assert_eq!(for_build(n.builds.first), n);
        assert!(n.covers(n.builds.last) && !n.covers(n.builds.last + 1));
        assert_eq!(for_build(n.builds.last + 1), n);
        assert_eq!(for_build(0), n);
    }

    #[test]
    fn folders_end_with_a_slash_and_names_have_none() {
        let p = &newest().paths;
        for dir in [
            &p.particles.abilities,
            &p.animation.graphs,
            &p.materials.defaults,
            &p.panorama.images,
            &p.panorama.styles,
            &p.localization.hero_names,
            &p.voice.events,
            &p.voice.sounds,
        ] {
            assert!(dir.ends_with('/') && !dir.starts_with('/'), "{dir}");
        }
        for name in
            [&p.animation.clips, &p.animation.menu_graph, &p.panorama.hero_background, &p.localization.hero_names_english, &p.voice.hero_events, &p.install.exe]
        {
            assert!(!name.contains('/') && !name.is_empty(), "{name}");
        }
        assert_eq!(p.physics.donors.len(), 4);
    }

    #[test]
    fn unknown_fields_are_refused() {
        let text = format!("{}\n[extra]\nx = 1\n", ENTRIES[0]);
        assert!(toml::from_str::<GameData>(&text).is_err());
        let typo = ENTRIES[0].replace("heat_template", "heat_templat");
        assert!(toml::from_str::<GameData>(&typo).is_err());
    }
}
