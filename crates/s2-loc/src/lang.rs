//! The localizer's languages and the gender classes each accepts.

// Gender codes m, f, n, c, mp, ma, mi are 1..=7; a 0 entry is not a gender of that language.
const LANGS: [(&str, [u8; 8]); 29] = [
    ("english", [0; 8]),
    ("german", [0, 1, 2, 3, 0, 0, 0, 0]),
    ("french", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("italian", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("koreana", [0; 8]),
    ("spanish", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("schinese", [0; 8]),
    ("tchinese", [0; 8]),
    ("russian", [0, 1, 2, 3, 0, 0, 0, 0]),
    ("thai", [0; 8]),
    ("japanese", [0; 8]),
    ("portuguese", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("polish", [0, 0, 1, 2, 0, 3, 4, 5]),
    ("danish", [0, 0, 0, 1, 2, 0, 0, 0]),
    ("dutch", [0; 8]),
    ("finnish", [0; 8]),
    ("norwegian", [0, 1, 2, 3, 0, 0, 0, 0]),
    ("swedish", [0, 0, 0, 1, 2, 0, 0, 0]),
    ("hungarian", [0; 8]),
    ("czech", [0, 0, 1, 2, 0, 0, 3, 4]),
    ("romanian", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("turkish", [0; 8]),
    ("brazilian", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("bulgarian", [0, 1, 2, 3, 0, 0, 0, 0]),
    ("greek", [0, 1, 2, 3, 0, 0, 0, 0]),
    ("ukrainian", [0, 1, 2, 3, 0, 0, 0, 0]),
    ("latam", [0, 1, 2, 0, 0, 0, 0, 0]),
    ("vietnamese", [0; 8]),
    ("indonesian", [0; 8]),
];

#[derive(Debug, Clone, Copy)]
pub(crate) struct Lang {
    /// The English file: `:g`, `:p` and contexts are fatal, `[english]` pairs are kept.
    pub(crate) english: bool,
    pub(crate) genders: [u8; 8],
}

impl Lang {
    pub(crate) fn of(name: &str) -> Lang {
        let name = if name.eq_ignore_ascii_case("korean") { "koreana" } else { name };
        match LANGS.iter().position(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some(i) => Lang { english: i == 0, genders: LANGS[i].1 },
            // Unknown: not English, no genders.
            None => Lang { english: false, genders: [0; 8] },
        }
    }

    pub(crate) fn has_genders(&self) -> bool {
        self.genders.iter().any(|&g| g != 0)
    }
}
