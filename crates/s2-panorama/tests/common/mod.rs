#![allow(dead_code, reason = "each test file uses part of it")]

use std::collections::{BTreeMap, HashMap};

use s2_panorama::Kind;
use s2_testkit::{Corpus, Filter};
use s2_vpk::VpkArchive;

pub struct Game {
    pub archive: String,
    pub path: String,
    pub bytes: Vec<u8>,
    pub kind: Kind,
}

/// Every Panorama file of both archives, archive by archive, in path order.
pub fn panorama_files(corpus: &Corpus) -> Vec<Game> {
    let filter = Filter { extensions: Kind::ALL.iter().map(|k| format!("{}_c", k.extension())).collect(), ..Filter::default() };
    let mut out = Vec::new();
    corpus.for_each(&filter, |item| {
        if let Some(kind) = Kind::from_path(item.path) {
            let archive = item.archive.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            out.push(Game { archive, path: item.path.to_owned(), bytes: item.bytes.to_vec(), kind });
        }
    });
    out
}

/// The two archives, opened once, for looking files up by path (lowercase).
pub struct Archives {
    pub vpks: Vec<(String, VpkArchive)>,
    pub index: HashMap<String, usize>,
}

impl Archives {
    pub fn open(corpus: &Corpus) -> Self {
        let mut vpks = Vec::new();
        let mut index = HashMap::new();
        for path in corpus.archives() {
            let name = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let vpk = VpkArchive::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            for e in vpk.entries().iter() {
                index.entry(e.path().to_ascii_lowercase()).or_insert(vpks.len());
            }
            vpks.push((name, vpk));
        }
        Self { vpks, index }
    }

    pub fn has(&self, path: &str) -> bool {
        self.index.contains_key(&path.to_ascii_lowercase())
    }

    /// The first archive's copy (citadel before core).
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let vpk = &self.vpks.get(*self.index.get(&path.to_ascii_lowercase())?)?.1;
        let e = vpk.get(&path.to_ascii_lowercase()).or_else(|| vpk.get(path))?;
        vpk.read_verified(e).ok()
    }
}

/// `m_InputDependencies` and `m_AdditionalInputDependencies` of a RED2 block: lowercase file name -> CRC.
pub fn input_crcs(red2: &[u8]) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    let Ok(doc) = s2_kv3::decode(red2) else { return out };
    let v = doc.to_value();
    let lists = ["m_InputDependencies", "m_AdditionalInputDependencies"].map(|k| v.get(k).and_then(|d| d.as_array()).unwrap_or_default());
    for dep in lists.into_iter().flatten() {
        if let (Some(name), Some(crc)) = (dep.get("m_RelativeFilename").and_then(|n| n.as_str()), dep.get("m_nFileCRC").and_then(|c| c.as_u64())) {
            out.insert(name.to_ascii_lowercase(), crc as u32);
        }
    }
    out
}

/// What the compiler records for a shipped image: header size (0x0 for a vector image) and the source CRC.
pub fn image_info(archives: &Archives, path: &str) -> Option<s2_panorama::ImageInfo> {
    use s2_resource::{FourCC, Resource};
    let bytes = archives.read(&format!("{path}_c"))?;
    let r = Resource::parse(&bytes).ok()?;
    let (width, height) = if path.ends_with(".vtex") {
        let h = s2_texture::Header::parse(r.data().ok()?).ok()?;
        (h.width, h.height)
    } else {
        (0, 0)
    };
    let crc = r.find(FourCC::RED2).and_then(|(_, b)| input_crcs(b).get(&s2_panorama::table::source_name(path)).copied());
    Some(s2_panorama::ImageInfo { width, height, source_crc: crc.unwrap_or(0) })
}
