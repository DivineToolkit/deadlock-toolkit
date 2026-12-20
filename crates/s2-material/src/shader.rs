//! What a shader declares, read from its compiled `.vcs` files: features, rules, modes, variables with type,
//! default and range, and for textures the format and channel packing the compiler builds for the slot.
//!
//! `m_shaderName` `x.vfx` names `shaders/vfx/x_pc_50_features.vcs` and its programs (`_vs`, `_ps`, …) in a shader
//! VPK. Each `.vcs` is a resource whose DATA is KV3; the features file lists the shader's features (`F_*`), their
//! rules, the modes and the variable descriptions, and each program file its own variables and static combos.

use s2_kv3::Value as Kv;
use s2_resource::{FourCC, Resource};
use s2_vpk::VpkArchive;

use crate::{Error, Result};

/// The largest `.vcs` file read; the game's largest is about 40 MiB.
pub const MAX_FILE: u64 = 256 << 20;

/// One feature (`F_*`, a static combo the material picks).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Feature {
    pub name: String,
    pub min: u64,
    pub max: u64,
    /// The names of the values, when the shader gives them (`["No", "World Space", "Object Space"]`).
    pub labels: Vec<String>,
    /// The editor group (`m_szAliasName`, e.g. `Translucency`).
    pub group: String,
}

/// A rule between features, such as `F_ALPHA_TEST` and `F_TRANSLUCENT` not allowed together.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rule {
    /// `VFX_RULE_ALLOW_NUM`, `VFX_RULE_REQUIRES`, …
    pub rule: String,
    /// The features it names, in order (for `REQUIRES`, the first needs the others).
    pub features: Vec<String>,
    /// `m_nExtraRuleData` up to its first -1: `[n, count]` in every game shader, `count` being the number of
    /// features named. `ALLOW_NUM` allows at most `n` of them set; `REQUIRES` needs, when the first is set, `n` of the
    /// others set (the rule messages say so; the evaluating code was not read).
    pub extra: Vec<i64>,
    pub message: String,
}

/// A mode the engine creates the shader for (`Depth`, `Forward`, …) and the shader it falls back to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mode {
    pub name: String,
    pub fallback: String,
}

/// Four lanes as the description stores them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lanes {
    Float([f32; 4]),
    Int([i32; 4]),
}

/// One channel processor: how the compiler fills some channels of a texture from input variables.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Channel {
    /// `m_nChannelDesc`, one byte per output: high nibble the output channel, low nibble the input channel, `ff` unused.
    pub desc: [u8; 4],
    /// The input variables (`TextureColor1`, …) by name.
    pub inputs: Vec<String>,
    /// 1 sRGB, 0 linear.
    pub output_color_space: u32,
    /// The mip filter, e.g. `Box`, `AlphaWeighted`, `PreserveCoverage`.
    pub mip: String,
}

/// What a texture variable expects.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextureSlot {
    /// `m_outputTextureFormat`, the shader compiler's own numbering: 27 BC7, 24 ATI1N, 25 ATI2N in this game;
    /// `u32::MAX` for an input (source image) variable.
    pub output_format: u32,
    pub input_color_space: u32,
    /// `m_szTextureFileEnding`, the suffix of the source image an input variable takes (`color`, `normal`, …).
    pub file_ending: String,
    pub default_input: String,
    /// The channel processors that build the slot, in order.
    pub channels: Vec<Channel>,
}

impl TextureSlot {
    /// The format name for the codes matched against the game's textures; `None` for others.
    pub fn format_name(&self) -> Option<&'static str> {
        match self.output_format {
            27 => Some("BC7"),
            24 => Some("ATI1N"),
            25 => Some("ATI2N"),
            _ => None,
        }
    }
}

/// One variable description. A name can be described more than once (`g_tColor` once per packing).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Variable {
    pub name: String,
    /// The file it was read from: `features`, `vs`, `ps`, …
    pub program: String,
    /// `m_type`, as the game's shaders use it: 1 float, 2 to 4 float2 to float4, 5 int, 9 bool, 14 2D texture,
    /// 15 3D texture, 16 cube texture, 19 matrix; higher values are buffers and other resources.
    pub ty: u32,
    /// `m_sourceType`: 0 is set by the material.
    pub source: u32,
    pub ui_group: String,
    pub default: Option<Lanes>,
    pub min: Option<Lanes>,
    pub max: Option<Lanes>,
    pub layer: i64,
    pub texture: Option<TextureSlot>,
}

impl Variable {
    /// Set from the material's params (`m_sourceType` 0).
    pub fn is_material_input(&self) -> bool {
        self.source == 0
    }
}

/// What one shader declares.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ShaderInfo {
    /// The name as the material gives it, e.g. `pbr.vfx`.
    pub name: String,
    /// The VPK paths read, the features file first.
    pub files: Vec<String>,
    pub description: String,
    /// `m_nVersion` of the features file.
    pub version: i64,
    pub dev_shader: bool,
    pub features: Vec<Feature>,
    pub rules: Vec<Rule>,
    pub modes: Vec<Mode>,
    pub variables: Vec<Variable>,
    /// Static combos of the programs (`S_*`), each name once.
    pub static_combos: Vec<String>,
}

fn bad(name: &str, reason: impl Into<String>) -> Error {
    Error::Shader { name: name.to_owned(), reason: reason.into() }
}

fn s(v: &Kv, key: &str) -> String {
    v.get(key).and_then(Kv::as_str).unwrap_or_default().to_owned()
}

fn i(v: &Kv, key: &str) -> Option<i64> {
    v.get(key).and_then(Kv::as_i64)
}

fn u(v: &Kv, key: &str) -> Option<u64> {
    v.get(key).and_then(Kv::as_u64)
}

fn arr<'v>(v: &'v Kv, key: &str) -> &'v [Kv] {
    v.get(key).and_then(Kv::as_array).unwrap_or_default()
}

fn lanes(v: &Kv, float: &str, int: &str) -> Option<Lanes> {
    let four = |key: &str| -> Option<Vec<&Kv>> {
        let a = v.get(key)?.as_array()?;
        (a.len() == 4).then(|| a.iter().collect())
    };
    if let Some(a) = four(float) {
        let f: Vec<f32> = a.iter().map(|x| x.as_f64().map(|d| d as f32)).collect::<Option<_>>()?;
        return f.try_into().ok().map(Lanes::Float);
    }
    let a = four(int)?;
    let n: Vec<i32> = a.iter().map(|x| x.as_i64().and_then(|d| i32::try_from(d).ok())).collect::<Option<_>>()?;
    n.try_into().ok().map(Lanes::Int)
}

fn channel(p: &Kv, vars: &[Kv]) -> Channel {
    let desc = match p.get("m_nChannelDesc") {
        Some(Kv::Blob(b)) => b.as_slice().try_into().unwrap_or([0xFF; 4]),
        _ => [0xFF; 4],
    };
    let inputs = arr(p, "m_nInputTextures")
        .iter()
        .filter_map(Kv::as_i64)
        .filter_map(|ix| usize::try_from(ix).ok())
        .filter_map(|ix| vars.get(ix))
        .map(|v| s(v, "m_szName"))
        .collect();
    Channel { desc, inputs, output_color_space: u(p, "m_outputColorSpace").unwrap_or(0) as u32, mip: s(p, "m_mipProcessingCommand") }
}

fn variables(program: &str, data: &Kv, out: &mut Vec<Variable>) {
    let vars = arr(data, "m_variableDescriptionArray");
    let processors = arr(data, "m_textureChannelProcessorArray");
    for v in vars {
        let texture = v.get("m_outputTextureFormat").map(|_| TextureSlot {
            output_format: u(v, "m_outputTextureFormat").and_then(|x| u32::try_from(x).ok()).unwrap_or(u32::MAX),
            input_color_space: u(v, "m_inputColorSpace").unwrap_or(0) as u32,
            file_ending: s(v, "m_szTextureFileEnding"),
            default_input: s(v, "m_defaultInputTexture"),
            channels: arr(v, "m_nChannelInfoIndex")
                .iter()
                .filter_map(Kv::as_i64)
                .filter_map(|ix| usize::try_from(ix).ok())
                .filter_map(|ix| processors.get(ix))
                .map(|p| channel(p, vars))
                .collect(),
        });
        out.push(Variable {
            name: s(v, "m_szName"),
            program: program.to_owned(),
            ty: u(v, "m_type").unwrap_or(0) as u32,
            source: u(v, "m_sourceType").unwrap_or(u64::MAX).min(u64::from(u32::MAX)) as u32,
            ui_group: s(v, "m_szUiGroup"),
            default: lanes(v, "m_flDefault", "m_intDefault"),
            min: lanes(v, "m_flMin", "m_intMin"),
            max: lanes(v, "m_flMax", "m_intMax"),
            layer: i(v, "m_nLayerId").unwrap_or(-1),
            texture,
        });
    }
}

fn data_of(name: &str, file: &str, bytes: &[u8]) -> Result<Kv> {
    let r = Resource::parse(bytes)?;
    let (_, data) = r.find(FourCC::DATA).ok_or_else(|| bad(name, format!("{file} has no DATA block")))?;
    let doc = s2_kv3::decode(data).map_err(|source| Error::Kv3 { block: "DATA", source })?;
    Ok(doc.to_value())
}

/// The stem of a `.vfx` name: `pbr.vfx` → `pbr` (see [`crate::shader_stem`]).
pub fn stem(shader: &str) -> Option<&str> {
    crate::shader_stem(shader)
}

// `shaders/vfx/pbr_pc_50_ps.vcs` with prefix `shaders/vfx/pbr_pc_50_` → `ps`.
fn program_of<'p>(path: &'p str, prefix: &str) -> Option<&'p str> {
    path.strip_prefix(prefix)?.strip_suffix(".vcs").filter(|p| !p.is_empty())
}

impl ShaderInfo {
    /// Reads a shader as the engine finds it: `CVfx::CreateFromVcs` opens each `.vcs` on its own through the `GAME`
    /// search path, so every file comes from the first archive in `vpks` that has it. The game's order is addon
    /// archives first, then `citadel`, then `core` (`CMaterialSystem2::Init` adds each `GAME` path's
    /// `shaders_pc.vpk` in that order).
    pub fn load(vpks: &[&VpkArchive], shader: &str) -> Result<ShaderInfo> {
        let stem = stem(shader).ok_or_else(|| bad(shader, "not a .vfx name"))?.to_ascii_lowercase();
        let prefix = format!("shaders/vfx/{stem}_pc_50_");
        let features = format!("{prefix}features.vcs");
        if !vpks.iter().any(|v| v.get(&features).is_some()) {
            return Err(bad(shader, format!("no {features} in the archives")));
        }
        let mut names: Vec<String> = vpks
            .iter()
            .flat_map(|v| v.entries().iter().map(|e| e.path().to_owned()))
            .filter(|p| program_of(p, &prefix).is_some_and(|x| !x.contains('/')))
            .collect();
        names.sort_by_key(|p| (*p != features, p.clone()));
        names.dedup();
        let mut files = Vec::with_capacity(names.len());
        for n in &names {
            let (vpk, e) = vpks.iter().find_map(|v| v.get(n).map(|e| (v, e))).ok_or_else(|| bad(shader, format!("{n} vanished")))?;
            if e.size() > MAX_FILE {
                return Err(bad(shader, format!("{n} is larger than {MAX_FILE} bytes")));
            }
            let bytes = vpk.read(e)?;
            files.push((program_of(n, &prefix).unwrap_or_default().to_owned(), n.clone(), bytes));
        }
        let parts: Vec<(&str, &str, &[u8])> = files.iter().map(|(p, n, b)| (p.as_str(), n.as_str(), b.as_slice())).collect();
        Self::from_files(shader, &parts)
    }

    /// Reads a shader from its files: `(program, path, bytes)`, the program `features` first.
    pub fn from_files(shader: &str, files: &[(&str, &str, &[u8])]) -> Result<ShaderInfo> {
        let Some(((first, path, bytes), rest)) = files.split_first() else { return Err(bad(shader, "no files")) };
        if *first != "features" {
            return Err(bad(shader, "the features file must come first"));
        }
        let f = data_of(shader, path, bytes)?;
        let pd = f.get("m_programData").ok_or_else(|| bad(shader, "the features file has no m_programData"))?;
        let combos = arr(pd, "m_staticComboArray");
        let features: Vec<Feature> = combos
            .iter()
            .map(|c| Feature {
                name: s(c, "m_szName"),
                min: u(c, "m_nMin").unwrap_or(0),
                max: u(c, "m_nMax").unwrap_or(0),
                labels: arr(c, "m_stringArray").iter().filter_map(Kv::as_str).map(str::to_owned).collect(),
                group: s(c, "m_szAliasName"),
            })
            .collect();
        let rules = arr(pd, "m_staticComboRuleArray")
            .iter()
            .map(|r| {
                let kinds = arr(r, "m_argTypeArray");
                let idx = arr(r, "m_argIndexArray");
                let named: Vec<String> = kinds
                    .iter()
                    .zip(idx)
                    .filter(|(k, _)| k.as_str() == Some("VFX_RULE_TYPE_FEATURE"))
                    .filter_map(|(_, ix)| ix.as_i64().and_then(|ix| usize::try_from(ix).ok()))
                    .filter_map(|ix| features.get(ix).map(|f| f.name.clone()))
                    .collect();
                let extra = arr(r, "m_nExtraRuleData").iter().map_while(Kv::as_i64).take_while(|x| *x >= 0).collect();
                Rule { rule: s(r, "m_rule"), features: named, extra, message: s(r, "m_szErrorString") }
            })
            .collect();
        let modes = arr(&f, "m_modeArray").iter().map(|m| Mode { name: s(m, "m_szName"), fallback: s(m, "m_szShaderFallback") }).collect();
        let mut vars = Vec::new();
        variables("features", pd, &mut vars);
        let mut static_combos: Vec<String> = Vec::new();
        let mut paths = vec![(*path).to_owned()];
        for (program, path, bytes) in rest {
            let d = data_of(shader, path, bytes)?;
            variables(program, &d, &mut vars);
            for c in arr(&d, "m_staticComboArray") {
                let n = s(c, "m_szName");
                if !static_combos.contains(&n) {
                    static_combos.push(n);
                }
            }
            paths.push((*path).to_owned());
        }
        Ok(ShaderInfo {
            name: shader.to_owned(),
            files: paths,
            description: s(&f, "m_description"),
            version: i(&f, "m_nVersion").unwrap_or(0),
            dev_shader: f.get("m_bDevShader").and_then(Kv::as_bool).unwrap_or(false),
            features,
            rules,
            modes,
            variables: vars,
            static_combos,
        })
    }

    /// Whether a material param of that name feeds the shader: a feature or a variable, ASCII case ignored.
    pub fn declares(&self, param: &str) -> bool {
        self.feature(param).is_some() || self.variables_named(param).next().is_some()
    }

    pub fn feature(&self, name: &str) -> Option<&Feature> {
        self.features.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// Every description of that name, from every file.
    pub fn variables_named<'s>(&'s self, name: &'s str) -> impl Iterator<Item = &'s Variable> + 's {
        self.variables.iter().filter(move |v| v.name.eq_ignore_ascii_case(name))
    }

    /// The first description of that name in the features file, else in a program.
    pub fn variable(&self, name: &str) -> Option<&Variable> {
        self.variables.iter().find(|v| v.name.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use s2_kv3::{Compression, Document, Guid, Header, Node, Version};
    use s2_resource::ResourceBuf;

    fn vcs(v: Kv) -> Vec<u8> {
        let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::Zstd, dict_id: 0 };
        let doc = Document::new(header, Node::from_value(&v, Version::V5).unwrap());
        let mut buf = ResourceBuf::new(72);
        buf.push(FourCC::DATA, doc.encode().unwrap()).unwrap();
        buf.encode()
    }

    fn st(x: &str) -> Kv {
        Kv::String(x.into())
    }

    fn obj(m: Vec<(&str, Kv)>) -> Kv {
        Kv::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    fn four_f(v: [f64; 4]) -> Kv {
        Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect())
    }

    fn ints(v: &[i64]) -> Kv {
        Kv::Array(v.iter().map(|x| Kv::Int(*x)).collect())
    }

    fn features_file() -> Vec<u8> {
        let combo = |n: &str, max: u64| {
            obj(vec![
                ("m_szName", st(n)),
                ("m_nMin", Kv::UInt(0)),
                ("m_nMax", Kv::UInt(max)),
                ("m_stringArray", Kv::Array(vec![])),
                ("m_szAliasName", st("Translucency")),
            ])
        };
        let rule = obj(vec![
            ("m_rule", st("VFX_RULE_ALLOW_NUM")),
            ("m_argTypeArray", Kv::Array(vec![st("VFX_RULE_TYPE_FEATURE"), st("VFX_RULE_TYPE_FEATURE"), st("VFX_RULE_TYPE_UNKNOWN")])),
            ("m_argIndexArray", ints(&[1, 0, -1])),
            ("m_nExtraRuleData", ints(&[1, 2, -1])),
            ("m_szErrorString", st("not together")),
        ]);
        let input = obj(vec![
            ("m_szName", st("TextureColor1")),
            ("m_sourceType", Kv::UInt(0)),
            ("m_type", Kv::UInt(14)),
            ("m_flDefault", four_f([0.5, 0.5, 0.5, 0.0])),
            ("m_outputTextureFormat", Kv::UInt(u64::from(u32::MAX))),
            ("m_szTextureFileEnding", st("color")),
        ]);
        let slot = obj(vec![
            ("m_szName", st("g_tColor")),
            ("m_sourceType", Kv::UInt(0)),
            ("m_type", Kv::UInt(14)),
            ("m_outputTextureFormat", Kv::UInt(27)),
            ("m_nChannelInfoIndex", ints(&[0, -1, -1, -1])),
        ]);
        let reference = obj(vec![
            ("m_szName", st("g_flAlphaTestReference1")),
            ("m_sourceType", Kv::UInt(0)),
            ("m_type", Kv::UInt(1)),
            ("m_flDefault", four_f([0.5, 0.0, 0.0, 0.0])),
            ("m_flMin", four_f([0.01, 0.0, 0.0, 0.0])),
            ("m_flMax", four_f([0.99, 1.0, 1.0, 1.0])),
        ]);
        let processor = obj(vec![
            ("m_nChannelDesc", Kv::Blob(vec![0x00, 0x11, 0x22, 0xFF])),
            ("m_nInputTextures", ints(&[0, -1, -1, -1])),
            ("m_outputColorSpace", Kv::UInt(1)),
            ("m_mipProcessingCommand", st("Box")),
        ]);
        vcs(obj(vec![
            ("m_nVersion", Kv::Int(15)),
            ("m_description", st("Test.")),
            ("m_bDevShader", Kv::Bool(false)),
            ("m_modeArray", Kv::Array(vec![obj(vec![("m_szName", st("Depth")), ("m_szShaderFallback", st("depth_only.vfx"))])])),
            (
                "m_programData",
                obj(vec![
                    ("m_staticComboArray", Kv::Array(vec![combo("F_ALPHA_TEST", 1), combo("F_TRANSLUCENT", 1)])),
                    ("m_staticComboRuleArray", Kv::Array(vec![rule])),
                    ("m_variableDescriptionArray", Kv::Array(vec![input, slot, reference])),
                    ("m_textureChannelProcessorArray", Kv::Array(vec![processor])),
                ]),
            ),
        ]))
    }

    fn ps_file() -> Vec<u8> {
        let var = obj(vec![("m_szName", st("g_vColorTint1")), ("m_sourceType", Kv::UInt(0)), ("m_type", Kv::UInt(4)), ("m_flDefault", four_f([1.0; 4]))]);
        let combo = obj(vec![("m_szName", st("S_ALPHA_TEST"))]);
        vcs(obj(vec![("m_variableDescriptionArray", Kv::Array(vec![var])), ("m_staticComboArray", Kv::Array(vec![combo]))]))
    }

    #[test]
    fn reads_features_rules_variables_and_slots() {
        let (f, ps) = (features_file(), ps_file());
        let s = ShaderInfo::from_files("test.vfx", &[("features", "f.vcs", &f), ("ps", "ps.vcs", &ps)]).unwrap();
        assert_eq!((s.version, s.description.as_str(), s.files.len()), (15, "Test.", 2));
        assert_eq!(s.modes, [Mode { name: "Depth".into(), fallback: "depth_only.vfx".into() }]);
        assert_eq!(s.feature("f_alpha_test").map(|f| f.max), Some(1));
        assert_eq!(s.rules[0].features, ["F_TRANSLUCENT", "F_ALPHA_TEST"]);
        assert_eq!(s.rules[0].message, "not together");
        assert_eq!(s.rules[0].extra, [1, 2]);
        let r = s.variable("g_flAlphaTestReference1").unwrap();
        assert_eq!(r.min, Some(Lanes::Float([0.01, 0.0, 0.0, 0.0])));
        assert_eq!(r.default, Some(Lanes::Float([0.5, 0.0, 0.0, 0.0])));
        let slot = s.variable("g_tColor").unwrap().texture.clone().unwrap();
        assert_eq!(slot.format_name(), Some("BC7"));
        assert_eq!(slot.channels[0].inputs, ["TextureColor1"]);
        assert_eq!(slot.channels[0].desc, [0x00, 0x11, 0x22, 0xFF]);
        assert_eq!(s.variable("g_vColorTint1").unwrap().program, "ps");
        assert_eq!(s.static_combos, ["S_ALPHA_TEST"]);
        assert!(s.declares("F_TRANSLUCENT") && s.declares("G_VCOLORTINT1") && !s.declares("g_flVertexAOAmount1"));
    }

    #[test]
    fn refuses_what_is_not_a_shader() {
        let ps = ps_file();
        assert!(ShaderInfo::from_files("x.vfx", &[]).is_err());
        assert!(ShaderInfo::from_files("x.vfx", &[("ps", "ps.vcs", &ps)]).is_err());
        assert!(matches!(ShaderInfo::from_files("x.vfx", &[("features", "f.vcs", &ps)]), Err(Error::Shader { .. })));
        assert!(ShaderInfo::from_files("x.vfx", &[("features", "f.vcs", b"junk")]).is_err());
        assert_eq!(stem("pbr.vfx"), Some("pbr"));
        assert_eq!(stem("PBR.VFX"), Some("PBR"));
        assert_eq!(stem("a.vmat"), None);
        assert_eq!(stem(".vfx"), None);
        assert_eq!(stem("a/b.vfx"), None);
    }
}
