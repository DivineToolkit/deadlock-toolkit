//! The triangles the game draws by default, gathered by material.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::HashMap;

use crate::attr::attributes_of;
use crate::budget::Budget;
use crate::buffer::BufferInfo;
use crate::error::{Error, Result};
use crate::model::{BufferAt, Model};
use crate::skin::{vertices_of, Vertices};

/// Most influences a vertex of a part keeps: the most the packer's index formats hold.
const SLOTS: usize = 8;

/// The vertices and triangles of one material, in model space as stored.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct Part {
    /// `m_material` of the draw calls, a `.vmat` path.
    pub material: String,
    pub positions: Vec<[f32; 3]>,
    /// Empty when a draw call of the part has none; likewise tangents and UVs.
    pub normals: Vec<[f32; 3]>,
    /// Tangent with the sign of the bitangent `w * (N x T)` in `w`.
    pub tangents: Vec<[f32; 4]>,
    /// `TEXCOORD` 0 as stored.
    pub uv0: Vec<[f32; 2]>,
    /// Influences per vertex (0 for unskinned parts); slots past a vertex's own have weight 0 and any bone.
    pub influences: usize,
    /// Model skeleton bones, `influences` per vertex.
    pub joints: Vec<u16>,
    pub weights: Vec<f32>,
    /// Counter-clockwise triangles (the face normal `(b - a) x (c - a)` points out) as indices into the part's vertices.
    pub triangles: Vec<[u32; 3]>,
}

// A part being built: attributes kept while every draw so far had them.
struct Build {
    part: Part,
    rows: Vec<([u16; SLOTS], [f32; SLOTS])>,
    has: [bool; 3],
}

// Output bytes of one vertex: position, normal, tangent, uv, slots of bone and weight.
const VERTEX_BYTES: u64 = 12 + 12 + 16 + 8 + SLOTS as u64 * 6;

impl Model<'_> {
    /// What the game draws at LOD 0 with the default body groups ([`Model::default_draws`]), one [`Part`] per
    /// material in first-use order. Each draw call adds the vertices its triangles use; joints become model bones
    /// through the remapping table. Coordinates stay as stored (Z up, inches); converting them is the caller's.
    /// Each buffer is unpacked once; its unpacked bytes, what they decode to and the output count together against the
    /// buffer limit.
    pub fn default_parts(&self) -> Result<Vec<Part>> {
        let mut builds: Vec<Build> = Vec::new();
        let draws = self.default_draws()?;
        if draws.is_empty() {
            return Ok(Vec::new());
        }
        let mut budget = Budget::new(self.limits.buffer_limit());
        let infos: HashMap<BufferAt, BufferInfo> = self.buffers()?.into_iter().map(|b| (b.at, b)).collect();
        let info = |at: BufferAt| infos.get(&at).ok_or(Error::NoBuffer(at));
        let mut sources: HashMap<BufferAt, Source> = HashMap::new();
        let mut indices: HashMap<BufferAt, Vec<u8>> = HashMap::new();
        let mut bones: HashMap<usize, Vec<Option<usize>>> = HashMap::new();
        for d in draws {
            d.check_list()?;
            let at = *d.vertex_buffers.first().ok_or(Error::DrawCall { mesh: d.mesh, object: d.object, draw: d.draw, reason: "binds no vertex buffer" })?;
            let mut vertices = u64::MAX;
            for &vb in &d.vertex_buffers {
                vertices = vertices.min(u64::from(info(vb)?.count));
            }
            let raw = match indices.entry(d.index_buffer) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => {
                    let info = info(d.index_buffer)?;
                    budget.charge(u64::from(info.count) * u64::from(info.stride))?;
                    e.insert(self.decode_info(info)?)
                }
            };
            budget.charge(d.triangle_bytes())?;
            let tris = d.triangles_in(raw, vertices)?;
            let source = match sources.entry(at) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => e.insert(self.source(info(at)?, &mut budget)?),
            };
            let bones = match bones.entry(d.mesh) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => {
                    let run = self.mesh_remap(d.mesh)?;
                    budget.charge((run.len() * size_of::<Option<usize>>()) as u64)?;
                    e.insert(run)
                }
            };
            let b = match builds.iter().position(|b| b.part.material == d.material) {
                Some(i) => &mut builds[i],
                None => {
                    builds.push(Build { part: Part { material: d.material.clone(), ..Part::default() }, rows: Vec::new(), has: [true; 3] });
                    builds.last_mut().ok_or(Error::NoMeshes)?
                }
            };
            add(b, source, bones, &tris, at, &mut budget)?;
        }
        Ok(builds.into_iter().map(finish).collect())
    }

    // Everything a vertex buffer holds is decoded and counted, its unpacked bytes too; what no part takes is dropped here.
    fn source(&self, info: &BufferInfo, budget: &mut Budget) -> Result<Source> {
        budget.charge(u64::from(info.count) * u64::from(info.stride))?;
        let raw = self.decode_info(info)?;
        let unpacked = || Ok(Cow::Borrowed(raw.as_slice()));
        let data = attributes_of(info, unpacked, budget)?;
        Ok(Source {
            positions: data.positions().ok_or(Error::Vertex { at: info.at, semantic: "POSITION", reason: "missing" })?,
            normals: data.normals(),
            tangents: data.tangents(),
            uv0: data.uv(0),
            skin: vertices_of(info, unpacked, budget)?,
        })
    }
}

/// What a part takes from one vertex buffer.
struct Source {
    positions: Vec<[f32; 3]>,
    normals: Option<Vec<[f32; 3]>>,
    tangents: Option<Vec<[f32; 4]>>,
    uv0: Option<Vec<[f32; 2]>>,
    skin: Vertices,
}

fn add(b: &mut Build, from: &Source, bones: &[Option<usize>], tris: &[[u32; 3]], at: BufferAt, budget: &mut Budget) -> Result<()> {
    let Source { positions, normals, tangents, uv0, skin } = from;
    for (k, present) in [normals.is_some(), tangents.is_some(), uv0.is_some()].into_iter().enumerate() {
        b.has[k] &= present;
    }
    let mut map: HashMap<u32, u32> = HashMap::new();
    let p = &mut b.part;
    for t in tris {
        let mut out = [0u32; 3];
        for (k, &v) in t.iter().enumerate() {
            let next = u32::try_from(p.positions.len()).map_err(|_| Error::Vertex { at, semantic: "POSITION", reason: "too many vertices" })?;
            out[k] = *map.entry(v).or_insert(next);
            if out[k] != next {
                continue;
            }
            budget.charge(VERTEX_BYTES)?;
            let i = v as usize;
            let short = || Error::Vertex { at, semantic: "POSITION", reason: "an index past the decoded vertices" };
            p.positions.push(*positions.get(i).ok_or_else(short)?);
            if let Some(n) = normals {
                p.normals.push(*n.get(i).ok_or_else(short)?);
            }
            if let Some(t) = tangents {
                p.tangents.push(*t.get(i).ok_or_else(short)?);
            }
            if let Some(u) = uv0 {
                p.uv0.push(*u.get(i).ok_or_else(short)?);
            }
            let mut row = ([0u16; SLOTS], [0f32; SLOTS]);
            let width = skin.influences.min(SLOTS);
            for s in 0..width {
                let slot = i * skin.influences + s;
                let (joint, w) = skin.joints.get(slot).zip(skin.weights.get(slot)).map(|(&j, &w)| (j, w)).ok_or_else(short)?;
                let bone = match bones.get(usize::from(joint)).copied().flatten() {
                    Some(bone) => u16::try_from(bone).map_err(|_| Error::Vertex { at, semantic: "BLENDINDICES", reason: "a bone past 16 bits" })?,
                    None if w == 0.0 => 0,
                    None => return Err(Error::Vertex { at, semantic: "BLENDINDICES", reason: "a weighted joint maps to no model bone" }),
                };
                row.0[s] = bone;
                row.1[s] = w;
            }
            p.influences = p.influences.max(width);
            b.rows.push(row);
        }
        p.triangles.push(out);
    }
    Ok(())
}

fn finish(b: Build) -> Part {
    let mut p = b.part;
    let [n, t, u] = b.has;
    if !n {
        p.normals.clear();
    }
    if !t {
        p.tangents.clear();
    }
    if !u {
        p.uv0.clear();
    }
    let k = p.influences;
    p.joints = b.rows.iter().flat_map(|r| r.0[..k].to_vec()).collect();
    p.weights = b.rows.iter().flat_map(|r| r.1[..k].to_vec()).collect();
    p
}

#[cfg(test)]
mod tests {
    use s2_kv3::{Number, Version};

    use super::*;
    use crate::testutil::{field, skinned, two_meshes, MAT};

    #[test]
    fn a_skinned_draw_gives_one_part_with_model_bones() {
        let fields =
            vec![field("POSITION", 6, 0), field("NORMAL", 42, 12), field("TEXCOORD", 34, 16), field("BLENDINDICES", 30, 20), field("BLENDWEIGHT", 28, 24)];
        let frame: u32 = (512 << 22) | (512 << 12) | 1;
        let vertex = |x: f32, j: [u8; 4], w: [u8; 4]| {
            let mut v: Vec<u8> = [x, 0.0, 0.0].iter().flat_map(|f| f.to_le_bytes()).collect();
            v.extend(frame.to_le_bytes());
            v.extend([0x00, 0x3C, 0x00, 0x38]);
            v.extend(j);
            v.extend(w);
            v
        };
        let f = skinned(28, fields, [vertex(1.0, [1, 0, 0, 0], [255, 0, 0, 0]), vertex(2.0, [0, 1, 0, 0], [128, 127, 0, 0])].concat());
        let parts = Model::parse(&f).unwrap().default_parts().unwrap();
        assert_eq!(parts.len(), 1);
        let p = &parts[0];
        assert_eq!(p.material, MAT);
        // Indices 0, 1, 1: two vertices.
        assert_eq!(p.triangles, [[0, 1, 1]]);
        assert_eq!(p.positions, [[1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
        assert_eq!(p.normals.len(), 2);
        assert_eq!(p.tangents[0][3], 1.0);
        assert_eq!(p.uv0, [[1.0, 0.5]; 2]);
        assert_eq!(p.influences, 4);
        // Stored as mesh-local 1, 0, 0, 0 and 0, 1, 0, 0; the remapping run is [1, 0].
        assert_eq!(p.joints, [0, 1, 1, 1, 1, 0, 1, 1]);
        assert_eq!(p.weights[..2], [1.0, 0.0]);
    }

    #[test]
    fn draws_of_one_material_merge_and_hidden_meshes_stay_out() {
        let f = two_meshes(Version::V5);
        let m = Model::parse(&f).unwrap();
        let parts = m.default_parts().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].triangles, [[0, 1, 2], [3, 4, 5]]);
        assert_eq!((parts[0].positions.len(), parts[0].influences, parts[0].normals.len()), (6, 0, 0));
        let mut m = Model::parse(&f).unwrap();
        m.data.doc_mut().set_number(&"m_refLODGroupMasks[1]".parse().unwrap(), Number::UInt(2)).unwrap();
        assert_eq!(m.default_parts().unwrap()[0].positions.len(), 3);
        let small = crate::Limits::new(None).with_max_buffer_bytes(100);
        assert!(matches!(Model::parse_with(&f, small).unwrap().default_parts(), Err(Error::TooLarge { .. })));
    }
}
