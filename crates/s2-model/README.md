# s2-model

Compiled Source 2 models (`vmdl_c`), read and written the way the game's files have them and `meshsystem.dll` loads them.

- `Model::parse` reads the container, `DATA`, `CTRL` (both mesh-entry key forms) and every mesh's `MDAT`, and fails exactly where the engine fails the load: block indices out of the table, the wrong FourCC at an index, a mesh without data or buffers, a KV3 block that does not decode.
- `Model::roles` says what each block is for; `Model::oddities` lists what the engine lets through but no game file does (a buffer pointing at the wrong kind, an unreferenced or shared block).
- Typed, read-only views over the documents: model name, flags and key-value text, the skeleton, material and body groups, LODs, animation graph and skeleton references; per mesh its buffers, scene objects with bounds and draw calls, skeleton and attachments.
- Edits that change only their leaves: an attachment's bone, offset or rotation in every `MDAT` at once (added where missing, in the saver's wire shape), a material in every draw call and material group with the reference list following, model and bone flags.
- More edits: attachments removed, weights, root-transform and ignore-rotation flags; a mesh that lacks an attachment gets all of it, so every `MDAT` stays identical. Material names are checked (a `.vmat` path, no `_c`). The key-value text can be replaced.
- `Model::camera_attachments`: the attachments `client.dll` reads for its cameras (pivots, pose sets up to the first gap, `portrait_camera`) plus the names the model's key-value text gives its scene cameras (`CitadelModelSceneData_t`) and tool cameras (`AttachmentCameraData`); a text that does not read leaves only those names out and is reported.
- `Model::fe_model`: the cloth simulation model (an error when it fails `FeModel::check`; `fe_model_unchecked` still reads it, for diagnosis) (`PHYS.m_pFeModel`, `PhysFeModelDesc_t`) as typed, read-only fields named after the schema: nodes (names, hashes, rest pose, parents, inverse masses, integrator), rods, stray radii, reverse offsets, node bases, control offsets, capsule and sphere colliders, wind bases, the collision tree and the solver settings. `FeModel::check` tests what every game file agrees on; `node_bones` maps nodes to skeleton bones by name without regard to case; `dynamic_slot`, `collision_radius`, `friction` and `collision_mask` read the per-dynamic-node arrays.
- `Model::bind_pose`: every bone's model-space bind pose (`BonePose`, with a 3x4 matrix in the layout of `m_invBindPose`), composed as `meshsystem.dll` does at model load (`sub_18003A330`, `sub_180030A70`): parent-relative poses chained from the root, a parent's scale (`m_boneScaleParent`) multiplying its children's offsets and scales, each composed rotation made unit length. In the game that scale is 1 within 2.04e-4 (other than 1 in 21,378 bones of 355 models) and moves a bone by at most 0.032 units. The poses meet the meshes' inverse bind poses within 5.5e-4 in rotation and 4.9e-3 of the distance in position; those stored inverses do not decide between scale rules.
- `Model::put_attachment`: writes a whole attachment into every mesh, in place where a mesh has it; a mesh without it gets it where the other meshes have it, so all meshes keep one order (as in every game model), also when the meshes disagreed. Bones are an empty name (a slot without a bone, as 845 game influences have) or a name a skeleton or the model's own copy of the attachment has.
- Physics as a block: `set_physics` replaces the `PHYS` block or adds one just before `CTRL` and points `CTRL.embedded_physics` at it; `remove_physics` takes it out. Out and back gives the same bytes.
- `Limits`: one heap budget for every decoded document of the model (buffer listings count against what is left); a lenient mode that reads `DATA`, `CTRL` and `MDAT` blocks with empty typed arrays and writes them mended. That is a repair: the engine refuses such a block and the model does not load.
- `Model::to_bytes` keeps the bytes of every block that did not change; a changed KV3 block is written in its own version and compression with its strings in the saver's order.
- Typed vertex layouts (`VertexLayout`, DXGI `Format` with sizes) for both buffer forms, and the old `MBUF`/`TBUF` layout (`vbib`), read and written in the compiler's layout.

Feature `mesh`: buffers decoded as `meshsystem.dll` decodes them (vertex stream versions 0 and 1, index stream, ZSTD, the full-size rule) to exactly `count * size` bytes, and written back so the engine decodes them to the given bytes (`Model::buffers`, `decode_buffer`, `set_buffer`; `stream` has the codecs). An unchanged buffer keeps Valve's bytes. The encoders reproduce Valve's streams: vertices at the compiler's version 1, level 3 (or at a stream's own version), indices as version 1; every stream of the game re-encodes to its own bytes, and the corpus test checks both directions against the reference codec. A new element count is written to the buffer's description and to the draw calls that draw the whole buffer, and refused when a draw call draws only part of it; `check_draw_calls` checks index ranges and indices against the buffers.

Also with `mesh`: `Model::vertices` decodes a vertex buffer's positions, blend indices and blend weights in every packing the engine's mesh packer writes (4 or 8 indices of 8 or 16 bits, 8- or 16-bit weights, no weights for one bone per vertex); 16-bit weights and 2 x 16-bit indices (R16G16_SINT) come from the packer only, no game file has them. Joints stay mesh-local and `Vertices::bones` maps them through the mesh's run of the remapping table, taken by the mesh's place in `CTRL` (equal to `m_nMeshIndex` in all 8,417 game meshes; the engine's use of the table was not read). The output counts against the buffer limit.

Also with `mesh`, the rest of the geometry:

- `Model::attributes` decodes every element of a vertex buffer to `Values`: plain formats as DXGI reads them (float, half, unorm, snorm, uint, sint), `NORMAL` in R32_UINT as the packed tangent frame unpacked as `meshsystem.dll` `sub_1800328D0` does (`unpack_tangent_frame`: octahedral normal in two 10-bit fields, tangent as an 11-bit angle about the normal from the basis of `sub_180030EA0`, handedness in bit 0) and in R8G8B8A8_UNORM as the 8-bit octahedral form (`sub_18002CE90`), blend elements as the mesh packer stores them, anything else raw with its format. `VertexData` gives positions, normals, tangents, UV sets and colours. Formats in the game: normals packed (10,038 buffers) or float with a float tangent (83); UVs R16G16_SNORM, R16G16_FLOAT, R32G32_FLOAT, read as stored with no scale or flip; colours R8G8B8A8_UNORM. Packer or reader only, in no game file: the 8-bit octahedral normal, R16G16_UNORM lightmap UVs.
- `Model::draws` resolves every draw call against its buffers (index size, base vertex, range, material, `m_bUseCompressedNormalTangent`, `m_bOnlyShadow`) with its mesh's LOD and body group masks; `Draw::drawn(lod, groups)` is a test `scenesystem.dll` makes when it gathers meshes by material attribute (`sub_18017C700`; the main render path was not read), `Model::default_mesh_groups` is `m_nDefaultMeshGroupMask`, `Model::default_draws` what the game draws at LOD 0 by default (shadow-only draw calls, which no game file has, left out), `Model::triangles` a draw call's triangles checked against its vertex buffers.
- `Model::default_parts` gathers those triangles by material, with positions, normals, tangents, UV 0, joints mapped to model bones and weights, in model space as stored (Z up, inches). Triangles are counter-clockwise seen from outside and the bitangent is `w * cross(N, T)` along growing V.
- All output counts against the buffer limit. Meshes in other files (models without flag `0x800000`) are not read; no game model has them.

Mesh import and physics generation are not in this version.

Corpus test (reads the installed game):

```
cargo test -p s2-model --release --test corpus -- --ignored --nocapture
cargo test -p s2-model --features mesh --release --test buffers -- --ignored --nocapture
cargo test -p s2-model --release --test fe -- --ignored --nocapture
cargo test -p s2-model --release --test pose -- --ignored --nocapture
cargo test -p s2-model --features mesh --release --test skin -- --ignored --nocapture
cargo test -p s2-model --release --test attach -- --ignored --nocapture
cargo test -p s2-model --features mesh --release --test attributes -- --ignored --nocapture
cargo test -p s2-model --features mesh --release --test draws -- --ignored --nocapture
```
