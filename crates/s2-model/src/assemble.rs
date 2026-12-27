//! The triangles of draw calls, those the game draws by default or chosen ones, gathered by material.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::HashMap;

use crate::attr::attributes_of;
use crate::budget::Budget;
use crate::buffer::BufferInfo;
use crate::draw::Draw;
use crate::error::{Error, Result};
use crate::model::{BufferAt, Model};
use crate::skin::{vertices_of, Vertices};

/// Most influences a vertex of a part keeps: the most the packer's index formats hold.
const SLOTS: usize = 8;

/// Vertices and triangles of one material, in model space as stored. A material drawn from both skinned and unskinned
/// vertex buffers gives two parts, so that every vertex of a skinned part has its weights; where the engine puts an
/// unskinned mesh of a skinned model was not traced.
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
    /// `TEXCOORD` 1 as stored, empty when no draw call of the part has it. Where only some have, the others repeat their
    /// `uv0`: our choice, what the engine reads from a buffer without it was not traced.
    pub uv1: Vec<[f32; 2]>,
    /// `COLOR` 0 (the packer's `VertexPaintTintColor`, or its older `color`) as stored, 0..=1 with no colour conversion:
    /// red, green and blue are an sRGB tint that multiplies the material's base colour. The environment shaders read
    /// alpha as the strength of that tint (0 leaves the base colour as it is), pbr as opacity; whether a material uses
    /// the colour at all is its shader's and features' choice. `COLOR` 1 is baked light (`PerVertexLighting`) and not
    /// in here. Empty when no draw call of the part has any. Where only some have, the others are white, which leaves
    /// the material as it is; what the engine gives a shader then was not traced. An element under the semantic name
    /// `VertexPaintTintColor` is not read.
    pub colors: Vec<[f32; 4]>,
    /// Influences per vertex (0 for unskinned parts); slots past a vertex's own have weight 0 and any bone.
    pub influences: usize,
    /// Model skeleton bones, `influences` per vertex.
    pub joints: Vec<u16>,
    pub weights: Vec<f32>,
    /// Counter-clockwise triangles (the face normal `(b - a) x (c - a)` points out) as indices into the part's vertices.
    pub triangles: Vec<[u32; 3]>,
}

// A part being built: normals, tangents and UVs kept while every draw so far had them, colours and second UVs once one has.
struct Build {
    part: Part,
    rows: Vec<([u16; SLOTS], [f32; SLOTS])>,
    has: [bool; 4],
    colored: bool,
    second_uv: bool,
}

// Output bytes of one vertex: position, normal, tangent, two uvs, colour, slots of bone and weight.
const VERTEX_BYTES: u64 = 12 + 12 + 16 + 8 + 8 + 16 + SLOTS as u64 * 6;

impl Model<'_> {
    /// What the game draws at LOD 0 with the default body groups: [`Model::parts`] of [`Model::default_draws`].
    pub fn default_parts(&self) -> Result<Vec<Part>> {
        self.parts(&self.default_draws()?)
    }

    /// The vertices and triangles of these draw calls, in their order, gathered into [`Part`]s in first-use order: one per
    /// material, or two where its draw calls are both skinned and unskinned (as in eight game models with all draws).
    /// Each draw call adds the vertices its triangles use; joints become model bones through the remapping table.
    /// Coordinates stay as stored (Z up, inches); converting them is the caller's. A draw call the caller made or
    /// changed is an error when it names a mesh, buffer or range the model does not have. Each buffer is unpacked once;
    /// its unpacked bytes, what they decode to and the output count together against the buffer limit.
    pub fn parts(&self, draws: &[Draw]) -> Result<Vec<Part>> {
        let mut builds: Vec<Build> = Vec::new();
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
            d.check_buffers(self.meshes.len())?;
            let at = *d.vertex_buffers.first().ok_or(Error::DrawCall { mesh: d.mesh, object: d.object, draw: d.draw, reason: "binds no vertex buffer" })?;
            let mut vertices = u64::MAX;
            for &vb in &d.vertex_buffers {
                vertices = vertices.min(u64::from(info(vb)?.count));
            }
            if info(d.index_buffer)?.stride != d.index_size {
                return Err(d.bad("its index size is not its index buffer's"));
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
            let skinned = source.skin.influences > 0;
            let b = match builds.iter().position(|b| b.part.material == d.material && (b.part.influences > 0) == skinned) {
                Some(i) => &mut builds[i],
                None => {
                    builds.push(Build {
                        part: Part { material: d.material.clone(), ..Part::default() },
                        rows: Vec::new(),
                        has: [true; 4],
                        colored: false,
                        second_uv: false,
                    });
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
            uv1: data.uv(1),
            colors: data.color(0),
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
    uv1: Option<Vec<[f32; 2]>>,
    colors: Option<Vec<[f32; 4]>>,
    skin: Vertices,
}

fn add(b: &mut Build, from: &Source, bones: &[Option<usize>], tris: &[[u32; 3]], at: BufferAt, budget: &mut Budget) -> Result<()> {
    let Source { positions, normals, tangents, uv0, uv1, colors, skin } = from;
    let second = uv1.as_ref().or(uv0.as_ref());
    for (k, present) in [normals.is_some(), tangents.is_some(), uv0.is_some(), second.is_some()].into_iter().enumerate() {
        b.has[k] &= present;
    }
    b.colored |= colors.is_some();
    b.second_uv |= uv1.is_some();
    let mut map: HashMap<u32, u32> = HashMap::new();
    let p = &mut b.part;
    // Before the loop: a draw call without triangles also decides which part takes the next one.
    let width = skin.influences.min(SLOTS);
    p.influences = p.influences.max(width);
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
            if let Some(u) = second {
                p.uv1.push(*u.get(i).ok_or_else(short)?);
            }
            p.colors.push(match colors {
                Some(c) => *c.get(i).ok_or_else(short)?,
                None => [1.0; 4],
            });
            let mut row = ([0u16; SLOTS], [0f32; SLOTS]);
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
            b.rows.push(row);
        }
        p.triangles.push(out);
    }
    Ok(())
}

fn finish(b: Build) -> Part {
    let mut p = b.part;
    let [n, t, u, second] = b.has;
    if !n {
        p.normals.clear();
    }
    if !t {
        p.tangents.clear();
    }
    if !u {
        p.uv0.clear();
    }
    if !second || !b.second_uv {
        p.uv1.clear();
    }
    if !b.colored {
        p.colors.clear();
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
    use crate::model::BufferList;
    use crate::testutil::{buffer, field, field_at, one_mesh, skinned, two_meshes, MAT};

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

    // One mesh with two vertex buffers of three vertices, the first with a colour, drawn as `draws` says.
    fn half_coloured(draws: &[(u64, i64, i64)]) -> Vec<u8> {
        let colour = [[255u8, 0, 128, 255], [0, 51, 0, 0], [255; 4]];
        let vertices: Vec<u8> = (0..3u8).flat_map(|i| [vec![0; 12], colour[usize::from(i)].to_vec()].concat()).collect();
        let raw = (false, false);
        let with = vec![field("POSITION", 6, 0), field("COLOR", 28, 12)];
        let buffers = vec![buffer(0, 3, 16, raw, with), buffer(0, 3, 16, raw, vec![field("POSITION", 6, 0), field("X", 28, 12)])];
        one_mesh(vertices, vec![0, 0, 1, 0, 2, 0], buffers, buffer(1, 3, 2, raw, vec![]), draws)
    }

    #[test]
    fn vertex_colours_come_as_stored() {
        let f = half_coloured(&[(0, 0, 3)]);
        let m = Model::parse(&f).unwrap();
        let parts = m.default_parts().unwrap();
        assert_eq!(parts[0].colors, [[1.0, 0.0, 128.0 / 255.0, 1.0], [0.0, 0.2, 0.0, 0.0], [1.0; 4]]);
        assert_eq!(parts, m.parts(&m.default_draws().unwrap()).unwrap());
    }

    #[test]
    fn an_uncoloured_draw_is_white_in_a_coloured_part() {
        let f = half_coloured(&[(0, 0, 3), (1, 0, 3)]);
        let m = Model::parse(&f).unwrap();
        let p = &m.default_parts().unwrap()[0];
        assert_eq!((p.positions.len(), p.triangles.len(), p.colors.len()), (6, 2, 6));
        assert_eq!((p.colors[1], &p.colors[3..]), ([0.0, 0.2, 0.0, 0.0], &[[1.0; 4]; 3][..]));
        // The order of the draw calls does not matter.
        let mut back = m.draws().unwrap();
        back.reverse();
        let q = m.parts(&back).unwrap().remove(0);
        assert_eq!((&q.colors[..3], q.colors[4]), (&[[1.0; 4]; 3][..], [0.0, 0.2, 0.0, 0.0]));
        let draws = m.draws().unwrap();
        let one = |i: usize| m.parts(&draws[i..=i]).unwrap().remove(0);
        assert_eq!((one(0).positions.len(), one(0).colors.len()), (3, 3));
        assert_eq!((one(1).positions.len(), one(1).colors.len()), (3, 0));
        assert_eq!(m.parts(&[]).unwrap(), []);
    }

    // One mesh with three vertex buffers of three vertices: with two UV sets, with the first only, with none.
    fn half_second_uv(draws: &[(u64, i64, i64)]) -> Vec<u8> {
        let vertices: Vec<u8> = (0..3).flat_map(|_| [vec![0; 12], vec![0x00, 0x3C, 0x00, 0x38], vec![0x00, 0x40, 0x00, 0xBC]].concat()).collect();
        let raw = (false, false);
        let fields = || vec![field("POSITION", 6, 0), field_at("TEXCOORD", 0, 34, 12), field_at("TEXCOORD", 1, 34, 16)];
        let buffers = (1..=3).rev().map(|n| buffer(0, 3, 20, raw, fields().into_iter().take(n).collect())).collect();
        one_mesh(vertices, vec![0, 0, 1, 0, 2, 0], buffers, buffer(1, 3, 2, raw, vec![]), draws)
    }

    const FIRST: [f32; 2] = [1.0, 0.5];
    const SECOND: [f32; 2] = [2.0, -1.0];

    #[test]
    fn a_second_uv_set_comes_as_stored() {
        let f = half_second_uv(&[(0, 0, 3), (0, 0, 3)]);
        let p = Model::parse(&f).unwrap().default_parts().unwrap().remove(0);
        assert_eq!((p.uv0, p.uv1), (vec![FIRST; 6], vec![SECOND; 6]));
    }

    #[test]
    fn a_part_without_a_second_uv_set_has_none() {
        let f = half_second_uv(&[(1, 0, 3)]);
        let p = Model::parse(&f).unwrap().default_parts().unwrap().remove(0);
        assert_eq!((p.uv0, p.uv1), (vec![FIRST; 3], vec![]));
    }

    #[test]
    fn a_draw_without_a_second_uv_set_repeats_its_first() {
        let f = half_second_uv(&[(0, 0, 3), (1, 0, 3), (2, 0, 3)]);
        let m = Model::parse(&f).unwrap();
        let mut draws = m.draws().unwrap();
        // A draw with neither set leaves the part without both.
        let p = m.parts(&draws).unwrap().remove(0);
        assert_eq!((p.positions.len(), p.uv0.len(), p.uv1.len()), (9, 0, 0));
        draws.truncate(2);
        let p = m.parts(&draws).unwrap().remove(0);
        assert_eq!((p.positions.len(), p.uv1), (6, [[SECOND; 3], [FIRST; 3]].concat()));
        draws.reverse();
        assert_eq!(m.parts(&draws).unwrap().remove(0).uv1, [[FIRST; 3], [SECOND; 3]].concat());
    }

    #[test]
    fn skinned_and_unskinned_draws_of_one_material_stay_apart() {
        let skin = vec![field("POSITION", 6, 0), field("BLENDINDICES", 30, 12), field("BLENDWEIGHT", 28, 16)];
        let vertex: Vec<u8> = [vec![0; 12], vec![0, 0, 0, 0], vec![255, 0, 0, 0]].concat();
        let raw = (false, false);
        let buffers = vec![buffer(0, 3, 20, raw, skin), buffer(0, 3, 20, raw, vec![field("POSITION", 6, 0)])];
        let f = one_mesh(vertex.repeat(3), vec![0, 0, 1, 0, 2, 0], buffers, buffer(1, 3, 2, raw, vec![]), &[(0, 0, 3), (1, 0, 3), (0, 0, 3)]);
        let m = Model::parse(&f).unwrap();
        let parts = m.default_parts().unwrap();
        let shape: Vec<_> = parts.iter().map(|p| (p.material.as_str(), p.positions.len(), p.influences, p.weights.len())).collect();
        assert_eq!(shape, [(MAT, 6, 4, 24), (MAT, 3, 0, 0)]);
        assert!(parts[0].weights.as_chunks::<4>().0.iter().all(|w| w.iter().sum::<f32>() == 1.0));
        // One without triangles makes no part of its own.
        let whole = m.draws().unwrap().remove(0);
        let mut empty = whole.clone();
        empty.index_count = 0;
        let parts = m.parts(&[empty, whole]).unwrap();
        assert_eq!(parts.iter().map(|p| (p.positions.len(), p.influences)).collect::<Vec<_>>(), [(3, 4)]);
    }

    #[test]
    fn baked_light_is_not_a_vertex_colour() {
        let fields = vec![field("POSITION", 6, 0), field_at("COLOR", 1, 28, 12)];
        let f = skinned(16, fields, vec![0x7F; 32]);
        assert!(Model::parse(&f).unwrap().default_parts().unwrap()[0].colors.is_empty());
    }

    #[test]
    fn draw_calls_that_do_not_fit_the_model_are_errors() {
        let f = two_meshes(Version::V5);
        let m = Model::parse(&f).unwrap();
        let draws = m.draws().unwrap();
        let refused = |edit: &dyn Fn(&mut Draw)| {
            let mut d = draws[0].clone();
            edit(&mut d);
            matches!(m.parts(&[d]), Err(Error::DrawCall { mesh, .. }) if mesh == 0 || mesh == 9)
        };
        assert!(refused(&|d| d.mesh = 9));
        assert!(refused(&|d| d.vertex_buffers = draws[1].vertex_buffers.clone()));
        assert!(refused(&|d| d.vertex_buffers = vec![d.index_buffer]));
        assert!(refused(&|d| d.vertex_buffers.clear()));
        assert!(refused(&|d| d.index_buffer = draws[1].index_buffer));
        assert!(refused(&|d| d.index_buffer = d.vertex_buffers[0]));
        assert!(refused(&|d| d.index_size = 4));
        assert!(refused(&|d| d.start_index = 3));
        assert!(refused(&|d| d.base_vertex = u32::MAX));
        // Also when an earlier draw call decoded the buffer.
        let mut wide = draws[0].clone();
        wide.index_size = 4;
        assert!(matches!(m.parts(&[draws[0].clone(), wide]), Err(Error::DrawCall { .. })));
        // A buffer the mesh does not have.
        let mut d = draws[0].clone();
        d.vertex_buffers = vec![BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 5 }];
        assert!(matches!(m.parts(&[d]), Err(Error::NoBuffer(_))));
    }

    #[test]
    fn a_wrong_index_size_is_refused_even_where_it_would_read() {
        let raw = (false, false);
        let f = one_mesh(vec![0; 36], vec![0; 12], vec![buffer(0, 3, 12, raw, vec![field("POSITION", 6, 0)])], buffer(1, 6, 2, raw, vec![]), &[(0, 0, 3)]);
        let m = Model::parse(&f).unwrap();
        let mut d = m.draws().unwrap().remove(0);
        assert!(m.parts(std::slice::from_ref(&d)).is_ok());
        d.index_size = 4;
        assert!(matches!(m.parts(&[d]), Err(Error::DrawCall { .. })));
    }

    #[test]
    fn colours_count_against_the_limit() {
        // Raw 48, decoded 3 * (12 + 16), positions 3 * 12, index buffer 6, triangle 12, bones 2, output 3 * 120.
        let f = half_coloured(&[(0, 0, 3)]);
        let need = 48 + 84 + 36 + 6 + 12 + 2 * size_of::<Option<usize>>() as u64 + 360;
        let limited = |n| Model::parse_with(&f, crate::Limits::new(None).with_max_buffer_bytes(n)).unwrap().default_parts().map(|p| p.len());
        assert!(matches!(limited(need - 1), Err(Error::TooLarge { .. })));
        // Without colours the output would take 16 bytes a vertex less.
        assert!(matches!(limited(need - 48), Err(Error::TooLarge { .. })));
        assert_eq!(limited(need).unwrap(), 1);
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
