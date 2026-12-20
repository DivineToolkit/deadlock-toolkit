//! Reading the game's compiled textures for the corpus tests: format and the compiler's mip filters.

use std::collections::HashMap;

use s2_testkit::Corpus;
use s2_vpk::VpkArchive;

/// What a test needs of a texture.
#[derive(Debug, Clone, PartialEq)]
pub struct Tex {
    pub format: Option<&'static str>,
    /// `Texture Compiler Version Mip X` entries of RED2, sorted.
    pub mips: Vec<String>,
    /// Compiled from its own `.vtex` source (a RED2 input dependency is a `.vtex`).
    pub standalone: bool,
}

pub struct Textures {
    paks: Vec<VpkArchive>,
    cache: HashMap<String, Option<Tex>>,
}

impl Textures {
    pub fn open(corpus: &Corpus) -> Self {
        let paks = corpus.archives().iter().filter(|p| p.to_string_lossy().ends_with("pak01_dir.vpk")).filter_map(|p| VpkArchive::open(p).ok()).collect();
        Textures { paks, cache: HashMap::new() }
    }

    /// A texture named as DATA names it (`….vtex`, without `_c`).
    pub fn get(&mut self, vtex: &str) -> Option<Tex> {
        if let Some(t) = self.cache.get(vtex) {
            return t.clone();
        }
        let t = self.read(vtex);
        self.cache.insert(vtex.to_owned(), t.clone());
        t
    }

    fn read(&self, vtex: &str) -> Option<Tex> {
        let path = format!("{vtex}_c");
        let (vpk, e) = self.paks.iter().find_map(|v| v.get(&path).map(|e| (v, e)))?;
        // The blocks end where the size field says; the pixels follow.
        let head = vpk.read_range(e, 0, 4).ok()?;
        let size = u64::from(u32::from_le_bytes(head.get(..4)?.try_into().ok()?)).min(e.size());
        let bytes = vpk.read_range(e, 0, size).ok()?;
        let r = s2_resource::Resource::parse(&bytes).ok()?;
        let (_, data) = r.find(s2_resource::FourCC::DATA)?;
        let format = s2_texture::Header::parse(data).ok().and_then(|h| h.format.name());
        let red2 = r.find(s2_resource::FourCC::RED2).and_then(|(_, b)| s2_kv3::decode(b).ok()).map(|d| d.to_value());
        let strings = |key: &str, field: &str| -> Vec<String> {
            red2.as_ref()
                .and_then(|v| v.get(key))
                .and_then(|a| a.as_array())
                .map(|a| a.iter().filter_map(|o| o.get(field).and_then(|s| s.as_str()).map(str::to_owned)).collect())
                .unwrap_or_default()
        };
        let mut mips: Vec<String> =
            strings("m_SpecialDependencies", "m_String").iter().filter_map(|s| s.strip_prefix("Texture Compiler Version Mip ").map(str::to_owned)).collect();
        mips.sort();
        mips.dedup();
        let standalone = strings("m_InputDependencies", "m_RelativeFilename").iter().any(|f| f.to_ascii_lowercase().ends_with(".vtex"));
        Some(Tex { format, mips, standalone })
    }
}
