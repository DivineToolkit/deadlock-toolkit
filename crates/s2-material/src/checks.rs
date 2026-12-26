//! Checks of a material against its shader: what the engine ignores, clamps or cannot draw as meant. The
//! engine does not refuse any of these; each finding says what happens instead.

use std::collections::BTreeMap;

use crate::alpha::{color_alpha, AlphaMeaning, Packing};
use crate::expr::{attribute_hash, Expr};
use crate::shader::{Lanes, ShaderInfo};
use crate::{Kind, Material, Value};

/// What the caller knows of a texture a slot names: its header format and how its channels and mips were made.
///
/// The packing evidence is [`TextureFacts::built`] when the caller made the texture's pixels (the packing it built
/// them with), else the compiler's mip filter names in RED2 ([`TextureFacts::mips`]). RED2 names the filters by the
/// texture compiler's fingerprints, which match the shader's mip commands only for the colour slots the alpha rules
/// cover; other slots are checked for format alone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct TextureFacts {
    /// The header's format name as `s2-texture` gives it (`BC7`, `ATI1N`, …).
    pub format: Option<String>,
    /// RED2 `Texture Compiler Version Mip …` filters, sorted; empty when unknown.
    pub mips: Vec<String>,
    /// Compiled from its own `.vtex` source: its packing is its own, not the slot's.
    pub standalone: bool,
    /// The packing the caller built the pixels with; it replaces [`TextureFacts::mips`] as evidence.
    pub built: Option<Packing>,
}

impl TextureFacts {
    pub fn new(format: Option<String>, mips: Vec<String>, standalone: bool) -> Self {
        let mut mips = mips;
        mips.sort();
        mips.dedup();
        TextureFacts { format, mips, standalone, built: None }
    }

    /// A texture whose pixels the caller built with `packing` (e.g. an alpha plan's
    /// [`ColorTexturePlan::packing`](crate::alpha::ColorTexturePlan::packing)). Use this after a plain pixel replace,
    /// which keeps the old RED2; `replace_filtered` renames its mip filters, so [`TextureFacts::from_red2`] serves.
    pub fn built(format: Option<String>, packing: Packing) -> Self {
        TextureFacts { format, mips: Vec::new(), standalone: false, built: Some(packing) }
    }

    /// The mip filters and standalone flag from a compiled texture's RED2 (the bytes up to the end of its blocks
    /// are enough); the format is left for the caller. A plain pixel replace keeps the old RED2, so it is no evidence
    /// for that rebuilt texture (use [`TextureFacts::built`]).
    pub fn from_red2(vtex_c: &[u8]) -> crate::Result<TextureFacts> {
        let r = s2_resource::Resource::parse(vtex_c)?;
        let Some((_, b)) = r.find(s2_resource::FourCC::RED2) else { return Ok(TextureFacts::default()) };
        let v = s2_kv3::decode(b).map_err(|source| crate::Error::Kv3 { block: "RED2", source })?.to_value();
        let strings = |key: &str, field: &str| -> Vec<String> {
            v.get(key)
                .and_then(|a| a.as_array())
                .map(|a| a.iter().filter_map(|o| o.get(field).and_then(|s| s.as_str()).map(str::to_owned)).collect())
                .unwrap_or_default()
        };
        let mips =
            strings("m_SpecialDependencies", "m_String").iter().filter_map(|s| s.strip_prefix("Texture Compiler Version Mip ").map(str::to_owned)).collect();
        let standalone = strings("m_InputDependencies", "m_RelativeFilename").iter().any(|f| f.to_ascii_lowercase().ends_with(".vtex"));
        Ok(TextureFacts::new(None, mips, standalone))
    }
}

/// One finding.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Finding {
    /// A param the shader does not declare: the engine ignores it.
    Undeclared { kind: Kind, name: String },
    /// A value outside its variable's range: the engine clamps it per lane.
    OutOfRange { name: String, value: [f32; 4], min: [f32; 4], max: [f32; 4] },
    /// A feature value outside the feature's range.
    FeatureOutOfRange { name: String, value: i32, min: u64, max: u64 },
    /// Features the shader's rules forbid together (`ALLOW_NUM`) or a feature without the one it requires. The
    /// rules are the material editor's: the resource compiler does not test them (it only clamps each feature to
    /// its range, and 391 game materials break one), so the engine loads such a set, and which combo it draws is not
    /// known. A warning, not an error.
    Rule { rule: String, features: Vec<String>, message: String },
    /// A slot names a texture the caller does not have (the game ships five such references; they load, and what
    /// is drawn for them was not checked).
    MissingTexture { slot: String, texture: String },
    /// The texture's format is none the shader compiles the slot to.
    TextureFormat { slot: String, texture: String, format: String, want: Vec<&'static str> },
    /// The colour texture's alpha holds another meaning than the material's features give it (e.g. metalness on
    /// an alpha-tested material): the engine reads it as the features say.
    AlphaPacking { slot: String, texture: String, meaning: AlphaMeaning, mips: Vec<String>, want: Vec<String> },
    /// The colour texture's alpha holds the right meaning, with other mip filters than the compiler uses for it. The
    /// engine does not read mip filters: only how the cut-out or blend looks at a distance changes.
    AlphaMips { slot: String, texture: String, meaning: AlphaMeaning, mips: Vec<String>, want: Vec<String> },
    /// An expression that does not decode.
    Expression { kind: Kind, name: String, error: String },
    /// `m_renderAttributesUsed` differs from what the expressions read: hashes read but not listed, names listed
    /// but not read.
    RenderAttributes { missing: Vec<u32>, unused: Vec<String> },
}

/// How much a finding matters in game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    /// No visible effect, or only quality.
    Note,
    /// The engine loads and draws something, maybe not what was meant.
    Warning,
    /// The engine cannot use the data as written.
    Error,
}

impl Finding {
    pub fn severity(&self) -> Severity {
        match self {
            Finding::Undeclared { .. } | Finding::AlphaMips { .. } => Severity::Note,
            Finding::Expression { .. } => Severity::Error,
            _ => Severity::Warning,
        }
    }

    /// A short class name for counting.
    pub fn class(&self) -> &'static str {
        match self {
            Finding::Undeclared { .. } => "undeclared param",
            Finding::OutOfRange { .. } => "value out of range",
            Finding::FeatureOutOfRange { .. } => "feature out of range",
            Finding::Rule { .. } => "feature rule",
            Finding::MissingTexture { .. } => "missing texture",
            Finding::TextureFormat { .. } => "texture format",
            Finding::AlphaPacking { .. } => "alpha packing",
            Finding::AlphaMips { .. } => "alpha mips",
            Finding::Expression { .. } => "expression",
            Finding::RenderAttributes { .. } => "render attributes",
        }
    }
}

fn feature_values(m: &Material<'_>) -> BTreeMap<String, i32> {
    m.params(Kind::Int)
        .filter_map(|p| match p.value {
            Value::Int(v) => Some((p.name.to_ascii_uppercase(), v)),
            _ => None,
        })
        .collect()
}

/// Runs every check. `textures` answers for a slot's `.vtex` path (`None`: the file is not there).
pub fn check(m: &Material<'_>, shader: &ShaderInfo, textures: &dyn Fn(&str) -> Option<TextureFacts>) -> Vec<Finding> {
    let mut out = Vec::new();
    for kind in Kind::ALL.into_iter().filter(|k| k.is_param()) {
        for p in m.params(kind) {
            if !shader.declares(p.name) {
                out.push(Finding::Undeclared { kind, name: p.name.to_owned() });
                continue;
            }
            if let (Some(f), Value::Int(v)) = (shader.feature(p.name), p.value) {
                if i64::from(v) < f.min as i64 || i64::from(v) > f.max as i64 {
                    out.push(Finding::FeatureOutOfRange { name: p.name.to_owned(), value: v, min: f.min, max: f.max });
                }
            }
            let (lanes, used) = match p.value {
                Value::Float(f) => ([f, 0.0, 0.0, 0.0], 1),
                Value::Vector(v) => (v, 4),
                _ => continue,
            };
            let Some(var) = shader.variables_named(p.name).find(|v| v.is_material_input()) else { continue };
            if let (Some(Lanes::Float(lo)), Some(Lanes::Float(hi))) = (var.min, var.max) {
                let out_of = (0..used).any(|i| lanes[i] < lo[i] || lanes[i] > hi[i]);
                if out_of {
                    out.push(Finding::OutOfRange { name: p.name.to_owned(), value: lanes, min: lo, max: hi });
                }
            }
        }
    }
    // Rules over feature values (absent features are 0).
    let values = feature_values(m);
    let set = |(f, asked): &(&String, &Option<u64>)| {
        let value = values.get(&f.to_ascii_uppercase()).map_or(0, |v| i64::from(*v));
        asked.map_or(value != 0, |v| i64::try_from(v) == Ok(value))
    };
    for r in &shader.rules {
        let n = r.extra.first().copied().unwrap_or(1);
        let mut named = r.features.iter().zip(&r.values);
        let broken = match r.rule.as_str() {
            "VFX_RULE_ALLOW_NUM" => named.filter(set).count() as i64 > n,
            "VFX_RULE_REQUIRES" => named.next().is_some_and(|first| set(&first)) && (named.filter(set).count() as i64) < n,
            _ => false,
        };
        if broken {
            out.push(Finding::Rule { rule: r.rule.clone(), features: r.features.clone(), message: r.message.clone() });
        }
    }
    // Textures: present, format and packing as the shader compiles the slot.
    let alpha = color_alpha(m);
    for (slot, texture) in m.textures() {
        let Some(facts) = textures(texture) else {
            out.push(Finding::MissingTexture { slot: slot.to_owned(), texture: texture.to_owned() });
            continue;
        };
        if facts.standalone {
            // Compiled from its own .vtex with its own settings, not the slot's.
            continue;
        }
        let mut formats: Vec<&'static str> = Vec::new();
        for t in shader.variables_named(slot).filter(|v| v.is_material_input()).filter_map(|v| v.texture.as_ref()) {
            // Code 27 is the compiler's compressed colour: BC7, or BC6H for an HDR source.
            let names: &[&'static str] = match t.format_name() {
                Some("BC7") => &["BC7", "BC6H"],
                Some(name) => &[name][..],
                None => &[],
            };
            for n in names {
                if !formats.contains(n) {
                    formats.push(n);
                }
            }
        }
        if let Some(format) = &facts.format {
            if !formats.is_empty() && !formats.contains(&format.as_str()) {
                out.push(Finding::TextureFormat { slot: slot.to_owned(), texture: texture.to_owned(), format: format.clone(), want: formats });
            }
        }
        let Some((c, p)) = alpha.as_ref().filter(|c| c.slot.eq_ignore_ascii_case(slot)).and_then(|c| Some((c, c.packing?))) else { continue };
        // What alpha holds, and the mip filters: from the caller's build, else from the compiler's RED2 names.
        let (opacity, mips) = match &facts.built {
            Some(b) => (b.alpha_is_opacity(), b.mips().iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()),
            None if facts.mips.is_empty() => continue,
            None => (facts.mips.iter().any(|m| m == "AlphaWeighted" || m == "PreserveCoverage"), facts.mips.clone()),
        };
        let want: Vec<String> = p.mips().iter().map(|s| (*s).to_owned()).collect();
        let (slot, texture, meaning) = (slot.to_owned(), texture.to_owned(), c.meaning);
        if opacity != p.alpha_is_opacity() {
            out.push(Finding::AlphaPacking { slot, texture, meaning, mips, want });
        } else if mips != want {
            out.push(Finding::AlphaMips { slot, texture, meaning, mips, want });
        }
    }
    out.extend(expression_findings(m));
    out
}

/// The expression checks alone (no shader needed).
pub fn expression_findings(m: &Material<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    for kind in [Kind::Dynamic, Kind::DynamicTexture] {
        for p in m.params(kind) {
            if let Value::Expression(b) = p.value {
                if let Err(e) = Expr::decode(b) {
                    out.push(Finding::Expression { kind, name: p.name.to_owned(), error: e.to_string() });
                }
            }
        }
    }
    let read = m.expression_attributes();
    let listed = m.render_attributes();
    let missing: Vec<u32> = read.iter().copied().filter(|h| !listed.iter().any(|n| attribute_hash(n) == *h)).collect();
    let unused: Vec<String> = listed.iter().filter(|n| !read.contains(&attribute_hash(n))).map(|n| (*n).to_owned()).collect();
    if !missing.is_empty() || !unused.is_empty() {
        out.push(Finding::RenderAttributes { missing, unused });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shader::{Channel, Feature, Rule, TextureSlot, Variable};
    use crate::testutil::Mat;

    fn var(name: &str, min: f32, max: f32) -> Variable {
        Variable {
            name: name.into(),
            program: "features".into(),
            ty: 1,
            source: 0,
            ui_group: String::new(),
            default: None,
            min: Some(Lanes::Float([min; 4])),
            max: Some(Lanes::Float([max; 4])),
            layer: 0,
            texture: None,
        }
    }

    fn slot(name: &str, format: u32, mips: &[&str]) -> Variable {
        let channels = mips.iter().map(|m| Channel { desc: [0; 4], inputs: vec![], output_color_space: 0, mip: (*m).into() }).collect();
        Variable {
            texture: Some(TextureSlot { output_format: format, input_color_space: 0, file_ending: String::new(), default_input: String::new(), channels }),
            ty: 14,
            ..var(name, 0.0, 0.0)
        }
    }

    fn pbr() -> ShaderInfo {
        let feature = |n: &str| Feature { name: n.into(), min: 0, max: 1, labels: vec![], group: String::new(), place: 0 };
        ShaderInfo {
            name: "pbr.vfx".into(),
            files: vec![],
            description: String::new(),
            version: 15,
            dev_shader: false,
            features: vec![feature("F_ALPHA_TEST"), feature("F_TRANSLUCENT"), feature("F_SELF_ILLUM")],
            rules: vec![
                Rule {
                    rule: "VFX_RULE_ALLOW_NUM".into(),
                    features: vec!["F_TRANSLUCENT".into(), "F_ALPHA_TEST".into()],
                    values: vec![None, None],
                    extra: vec![1, 2],
                    message: "not both".into(),
                },
                Rule {
                    rule: "VFX_RULE_REQUIRES".into(),
                    features: vec!["F_SELF_ILLUM".into(), "F_TRANSLUCENT".into()],
                    values: vec![None, None],
                    extra: vec![1, 2],
                    message: "needs".into(),
                },
            ],
            modes: vec![],
            variables: vec![
                var("g_flAlphaTestReference1", 0.01, 0.99),
                var("g_flSelfIllumScale1", 0.0, 10.0),
                var("g_vColorTint1", -1.0, 0.75),
                var("g_nCount", -10.0, 10.0),
                slot("g_tColor", 27, &["Box", "Box"]),
                slot("g_tColor", 27, &["AlphaWeighted", "PreserveCoverage"]),
                slot("g_tNormal", 27, &["HemiOctIsoRoughness_RG_B"]),
            ],
            static_combos: vec![],
            combos: vec![],
            program_rules: vec![],
            programs: vec![],
        }
    }

    #[test]
    fn findings_name_what_the_engine_does_instead() {
        let bytes = Mat::sample().build();
        let m = Material::parse(&bytes).unwrap();
        let facts = |t: &str| match t {
            "materials/test/a.vtex" => Some(TextureFacts::new(Some("BC7".into()), vec!["Box".into()], false)),
            _ => None,
        };
        let f = check(&m, &pbr(), &facts);
        let classes: Vec<&str> = f.iter().map(Finding::class).collect();
        // TextureBias is not declared; the tint's first lane (1.0) is above 0.75.
        assert!(f.contains(&Finding::Undeclared { kind: Kind::Float, name: "TextureBias".into() }));
        assert!(f.iter().any(|x| matches!(x, Finding::OutOfRange { name, .. } if name == "g_vColorTint1")));
        assert!(f.contains(&Finding::MissingTexture { slot: "g_tNormal".into(), texture: "materials/test/b.vtex".into() }));
        // Alpha test with a colour texture packed for metalness.
        assert!(f.iter().any(|x| matches!(x, Finding::AlphaPacking { meaning: AlphaMeaning::Translucency(_), .. })));
        // The sample's expression reads a hash nobody lists; $SELFILLUM is listed and not read.
        assert!(f.contains(&Finding::RenderAttributes { missing: vec![0x0403_0201], unused: vec!["$SELFILLUM".into()] }));
        assert!(!classes.contains(&"feature rule"));
        assert!(!classes.contains(&"texture format"));
    }

    #[test]
    fn rules_formats_and_packings() {
        let bytes = Mat { ints: vec![("F_ALPHA_TEST", 1), ("F_SELF_ILLUM", 1), ("F_TRANSLUCENT", 1)], ..Mat::sample() }.build();
        let m = Material::parse(&bytes).unwrap();
        let facts = |t: &str| match t {
            "materials/test/a.vtex" => Some(TextureFacts::new(Some("DXT5".into()), vec!["Box3".into()], false)),
            _ => Some(TextureFacts::new(Some("BC7".into()), vec![], true)),
        };
        let f = check(&m, &pbr(), &facts);
        assert!(f.iter().any(|x| matches!(x, Finding::Rule { message, .. } if message == "not both")));
        assert!(!f.iter().any(|x| matches!(x, Finding::Rule { message, .. } if message == "needs")));
        assert!(f.iter().any(|x| matches!(x, Finding::TextureFormat { format, .. } if format == "DXT5")));
        // Both alpha features: no meaning, so no packing to hold the texture to.
        assert!(!f.iter().any(|x| matches!(x, Finding::AlphaPacking { .. })));
        let bytes = Mat { ints: vec![("F_SELF_ILLUM", 1)], ..Mat::sample() }.build();
        let f = check(&Material::parse(&bytes).unwrap(), &pbr(), &facts);
        assert!(f.iter().any(|x| matches!(x, Finding::Rule { message, .. } if message == "needs")));
        let mut without = pbr();
        without.rules[1].values[1] = Some(0);
        let broken = |bytes: &[u8]| {
            check(&Material::parse(bytes).unwrap(), &without, &facts).iter().any(|x| matches!(x, Finding::Rule { message, .. } if message == "needs"))
        };
        assert!(!broken(&bytes), "it asks for the other to be off");
        assert!(broken(&Mat { ints: vec![("F_SELF_ILLUM", 1), ("F_TRANSLUCENT", 1)], ..Mat::sample() }.build()));
        // Opaque: alpha is metalness, packed Box; Box3 holds no opacity, so only the filter differs.
        assert!(f.iter().any(|x| matches!(x, Finding::AlphaMips { meaning: AlphaMeaning::Metalness, mips, .. } if mips == &["Box3"])));
        let bytes = Mat { ints: vec![("F_SELF_ILLUM", 3)], ..Mat::sample() }.build();
        let f = check(&Material::parse(&bytes).unwrap(), &pbr(), &facts);
        assert!(f.iter().any(|x| matches!(x, Finding::FeatureOutOfRange { value: 3, .. })));
    }

    fn colour_findings(f: &[Finding]) -> Vec<&Finding> {
        f.iter().filter(|x| matches!(x, Finding::AlphaPacking { .. } | Finding::AlphaMips { .. })).collect()
    }

    #[test]
    fn a_rebuilt_colour_texture_is_judged_by_what_the_caller_built() {
        use crate::alpha::{plan, AlphaMode, MipFilter, DEFAULT_METAL};
        let bytes = Mat { ints: vec![("F_SELF_ILLUM", 1)], floats: vec![], ..Mat::sample() }.build();
        let mut m = Material::parse(&bytes).unwrap();
        let red2 = |t: &str| (t == "materials/test/a.vtex").then(|| TextureFacts::new(Some("BC7".into()), vec!["Box".into()], false));
        assert!(colour_findings(&check(&m, &pbr(), &red2)).is_empty());
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        p.apply(&mut m, Some(DEFAULT_METAL)).unwrap();
        // The replaced pixels keep the old RED2, whose names describe the metalness packing.
        let f = check(&m, &pbr(), &red2);
        assert!(matches!(colour_findings(&f)[..], [Finding::AlphaPacking { .. }]));
        // Built as the plan asks: nothing to report.
        let built = |t: &str| (t == "materials/test/a.vtex").then(|| TextureFacts::built(Some("BC7".into()), p.color.packing));
        assert!(colour_findings(&check(&m, &pbr(), &built)).is_empty());
        // Opacity in alpha but Box mips: a quality note only.
        let mut boxed = p.color.packing;
        boxed.rgb_mip = MipFilter::Box;
        boxed.alpha_mip = Some(MipFilter::Box);
        let built = |t: &str| (t == "materials/test/a.vtex").then(|| TextureFacts::built(Some("BC7".into()), boxed));
        let f = check(&m, &pbr(), &built);
        let c = colour_findings(&f);
        assert!(matches!(c[..], [Finding::AlphaMips { .. }]));
        assert_eq!(c[0].severity(), Severity::Note);
        // A translucency texture with another mode's alpha filter: content right, mips differ.
        let red2 = |t: &str| (t == "materials/test/a.vtex").then(|| TextureFacts::new(Some("BC7".into()), vec!["AlphaWeighted".into(), "Box".into()], false));
        assert!(matches!(colour_findings(&check(&m, &pbr(), &red2))[..], [Finding::AlphaMips { .. }]));
    }

    #[test]
    fn a_colour_texture_rebuilt_with_the_plans_filters_names_them_in_its_red2() {
        use crate::alpha::{plan, AlphaMode, DEFAULT_METAL};
        let bytes = Mat { ints: vec![("F_SELF_ILLUM", 1)], floats: vec![], ..Mat::sample() }.build();
        let mut m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        p.apply(&mut m, Some(DEFAULT_METAL)).unwrap();
        // A Box-built texture rebuilt with the plan's filters: its RED2 now names them.
        let image = s2_texture::Image::rgba8(8, 8, [200, 100, 50, 128].repeat(64)).unwrap();
        let old = s2_texture::ati1n_texture(&image).unwrap();
        let filters = p.color.packing.texture_filters().unwrap();
        let new = s2_texture::Texture::parse(&old).unwrap().replace_filtered(0, &image, filters).unwrap();
        let mut facts = TextureFacts::from_red2(&new).unwrap();
        assert_eq!(facts.mips, ["AlphaWeighted", "PreserveCoverage"]);
        facts.format = Some("BC7".into());
        let red2 = |t: &str| (t == "materials/test/a.vtex").then(|| facts.clone());
        assert!(colour_findings(&check(&m, &pbr(), &red2)).is_empty());
    }

    #[test]
    fn severities() {
        let rule = Finding::Rule { rule: "VFX_RULE_ALLOW_NUM".into(), features: vec![], message: String::new() };
        assert_eq!(rule.severity(), Severity::Warning);
        assert_eq!(Finding::Undeclared { kind: Kind::Float, name: "x".into() }.severity(), Severity::Note);
        assert_eq!(Finding::Expression { kind: Kind::Dynamic, name: "x".into(), error: String::new() }.severity(), Severity::Error);
        let packing = Finding::AlphaPacking { slot: String::new(), texture: String::new(), meaning: AlphaMeaning::Metalness, mips: vec![], want: vec![] };
        assert_eq!(packing.severity(), Severity::Warning);
    }
}
