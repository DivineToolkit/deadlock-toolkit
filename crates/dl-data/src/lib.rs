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
    /// The builds this entry applies to.
    pub builds: BuildRange,
    /// Paths and names of files.
    pub paths: Paths,
    /// Field and parameter names.
    pub keys: Keys,
}

/// The Steam builds an entry was checked against, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct BuildRange {
    /// The first build.
    pub first: u64,
    /// The last build.
    pub last: u64,
}

/// Paths and names of files in the game.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Paths {
    /// Names in the install folder.
    pub install: Install,
    /// Particle effects.
    pub particles: Particles,
    /// Physics.
    pub physics: Physics,
    /// Animation.
    pub animation: Animation,
    /// Materials.
    pub materials: Materials,
    /// UI images and styles.
    pub panorama: Panorama,
    /// Scripts.
    pub scripts: Scripts,
    /// Hero names.
    pub localization: Localization,
    /// Voice lines.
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

/// Particle effects.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Particles {
    /// Ability effects, where a color over life operator can be copied from.
    pub abilities: String,
    /// The effect whose color over life operator is copied first.
    pub heat_template: String,
}

/// Physics of models.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Physics {
    /// Models whose physics shows how the game stores every kind of list.
    pub donors: Vec<String>,
}

/// Animation graphs and clips.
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

/// Materials.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Materials {
    /// The engine's default textures, which a material only falls back to.
    pub defaults: String,
}

/// The UI's images and style sheets.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Panorama {
    /// Where `file://{images}/` points.
    pub images: String,
    /// The folder of the style sheets.
    pub styles: String,
    /// The style sheet that names each hero's background.
    pub hero_background: String,
}

/// Game scripts.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Scripts {
    /// The hero definitions.
    pub heroes: String,
    /// The ability definitions.
    pub abilities: String,
}

/// Text files that are loose in `game/citadel`, not in the archives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Localization {
    /// The folder of the hero name files, one per language.
    pub hero_names: String,
    /// The English hero name file.
    pub hero_names_english: String,
}

/// Hero voice lines.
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
    /// Material keys.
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
    /// Whether `build` is inside this entry's range.
    pub fn covers(&self, build: u64) -> bool {
        (self.builds.first..=self.builds.last).contains(&build)
    }
}

// Every file in `data/` is listed here, with its name.
const ENTRIES: &[(&str, &str)] = &[("27334807.toml", include_str!("../data/27334807.toml"))];

#[expect(clippy::expect_used, reason = "the embedded entries are parsed by a test")]
fn entries() -> &'static [GameData] {
    static ALL: OnceLock<Vec<GameData>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<GameData> = ENTRIES.iter().map(|(_, t)| toml::from_str(t).expect("an embedded entry parses")).collect();
        all.sort_by_key(|e| e.builds.first);
        all
    })
}

/// The entry for the newest builds.
///
/// Panics only if the embedded data is invalid, which the tests rule out.
#[expect(clippy::expect_used, reason = "ENTRIES is not empty")]
pub fn newest() -> &'static GameData {
    entries().last().expect("at least one entry")
}

/// The entry for `build`: the one whose range holds it, else the newest one that starts at or before it, else the oldest.
///
/// Panics only if the embedded data is invalid, which the tests rule out.
#[expect(clippy::expect_used, reason = "ENTRIES is not empty")]
pub fn for_build(build: u64) -> &'static GameData {
    select(entries(), build).expect("at least one entry")
}

/// `entries` sorted by first build; `None` if empty.
fn select(entries: &[GameData], build: u64) -> Option<&GameData> {
    entries.iter().find(|e| e.covers(build)).or_else(|| entries.iter().rev().find(|e| e.builds.first <= build)).or_else(|| entries.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_range(first: u64, last: u64) -> GameData {
        let mut e: GameData = toml::from_str(ENTRIES[0].1).unwrap();
        e.builds = BuildRange { first, last };
        e
    }

    fn ranges(found: Option<&GameData>) -> Option<(u64, u64)> {
        found.map(|e| (e.builds.first, e.builds.last))
    }

    #[test]
    fn every_embedded_entry_parses_and_has_every_field() {
        for (name, text) in ENTRIES {
            let e: GameData = toml::from_str(text).unwrap_or_else(|err| panic!("{name}: {err}"));
            let (p, k) = (&e.paths, &e.keys.material);
            let mut texts = vec![
                &p.install.exe,
                &p.install.gameinfo,
                &p.install.addons_line,
                &p.particles.abilities,
                &p.particles.heat_template,
                &p.animation.graphs,
                &p.animation.hero_graph,
                &p.animation.menu_graph,
                &p.animation.clips,
                &p.materials.defaults,
                &p.panorama.images,
                &p.panorama.styles,
                &p.panorama.hero_background,
                &p.scripts.heroes,
                &p.scripts.abilities,
                &p.localization.hero_names,
                &p.localization.hero_names_english,
                &p.voice.events,
                &p.voice.hero_events,
                &p.voice.sounds,
                &k.textures,
                &k.name,
                &k.value,
                &k.color,
                &k.transmissive_color,
                &k.outline_mask,
            ];
            texts.extend(&p.physics.donors);
            assert!(!p.physics.donors.is_empty(), "{name}: no donors");
            for t in texts {
                assert!(!t.trim().is_empty(), "{name}: an empty field");
            }
            assert!(e.builds.first <= e.builds.last, "{name}: {:?}", e.builds);
        }
    }

    #[test]
    fn ranges_are_strictly_ordered_and_do_not_overlap() {
        let all: Vec<GameData> = ENTRIES.iter().map(|(_, t)| toml::from_str(t).unwrap()).collect();
        for w in all.windows(2) {
            assert!(w[0].builds.last < w[1].builds.first, "{:?} and {:?}", w[0].builds, w[1].builds);
        }
        assert_eq!(all.len(), entries().len());
    }

    #[test]
    fn every_data_file_is_registered_and_every_registration_has_a_file() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let mut on_disk: Vec<String> =
            std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".toml")).collect();
        on_disk.sort();
        let mut registered: Vec<String> = ENTRIES.iter().map(|(n, _)| (*n).to_owned()).collect();
        registered.sort();
        assert_eq!(on_disk, registered);
        for (name, text) in ENTRIES {
            assert_eq!(&std::fs::read_to_string(dir.join(name)).unwrap(), text, "{name}");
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
    fn selection_follows_the_ranges() {
        let all = [with_range(100, 200), with_range(300, 400)];
        let pick = |b| ranges(select(&all, b));
        assert_eq!(pick(50), Some((100, 200)), "below the first");
        assert_eq!(pick(150), Some((100, 200)));
        assert_eq!(pick(350), Some((300, 400)));
        assert_eq!(pick(250), Some((100, 200)), "in a gap");
        assert_eq!((pick(100), pick(200)), (Some((100, 200)), Some((100, 200))));
        assert_eq!((pick(300), pick(400)), (Some((300, 400)), Some((300, 400))));
        assert_eq!((pick(99), pick(201), pick(299)), (Some((100, 200)), Some((100, 200)), Some((100, 200))));
        assert_eq!(pick(401), Some((300, 400)), "above the newest");
        assert_eq!(pick(u64::MAX), Some((300, 400)));
    }

    #[test]
    fn selection_with_one_entry_and_none() {
        let one = [with_range(100, 200)];
        for b in [0, 99, 100, 150, 200, 201, u64::MAX] {
            assert_eq!(ranges(select(&one, b)), Some((100, 200)), "{b}");
        }
        assert!(select(&[], 5).is_none());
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
        let text = format!("{}\n[extra]\nx = 1\n", ENTRIES[0].1);
        assert!(toml::from_str::<GameData>(&text).is_err());
        let typo = ENTRIES[0].1.replace("heat_template", "heat_templat");
        assert!(toml::from_str::<GameData>(&typo).is_err());
    }
}
