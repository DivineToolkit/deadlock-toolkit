# Changelog

Changes to the crates of this repository, grouped by crate. **Breaking** marks a change that can stop a caller from
compiling.

## 0.2.0 - 2026-12-30

The first tagged release. The changes below are those since the workspace stood at version 0.1.0, which was not
tagged. A crate not named here has no change to its code since then. The tests that read the installed game are run
with `cargo test --workspace --all-features -- --ignored`.

### dl-data

#### Changed

- The facts cover game build 27678042; none of them differs from the builds before.

### s2-anim

#### Added

- Lenient reading, set with `Limits::with_lenient`: clips and skeletons whose `DATA` or `RED2` holds an empty typed
  array are read and written back mended. `Clip::mended` and `Skeleton::mended` list the mended blocks.
- `EmbeddedAnimations::holds_offsets` tells whether an animation stores offsets from the rest pose, and
  `BoneSample::over` puts such a sample on it.

### s2-kv3

#### Added

- `same_values` and `first_difference` compare two trees by value.
- `Node::from_value_after` builds a node from a value and keeps the old stored form where it can hold the value.
- `Node::into_version` moves a tree between KV3 versions 4 and 5.

### s2-material

#### Added

- `expr::matrix_color_tint3`. Expressions that call `MatrixColorTint3` now evaluate instead of being reported as
  unsupported.
- `ShaderInfo::combo_ids` works out which vertex and pixel program the engine picks for a material's features (`ComboIds`), and
  `ComboIds::sort_key` the number by which the particle system sorts what is equally deep.
- `ShaderInfo::settled` gives the features as they are after the shader's own rules.
- `ShaderInfo::combos` (`Combo`, `ComboSource`), `program_rules` and `programs`, `Feature::place`, `Rule::values` and
  `Mode::settings`.

#### Changed

- **Breaking:** the public API names types of `s2-texture`, so it follows that crate's breaking release.

#### Fixed

- `checks::check` heeds the value a shader's rule asks of a feature, as in a rule that needs another feature to be off.

### s2-model

#### Added

- Hitboxes: `Hitbox`, `HitboxSet`, `HitboxShape`, `Model::hitbox_sets` and `Mesh::hitbox_sets`.
- `Model::mesh_remap` is public.
- `Part::uv1`: the second set of texture coordinates.

#### Fixed

- A skinned draw call without triangles no longer makes a part of its own in `Model::parts`.

### s2-particle

#### Added

- Snapshot files: the `snapshot` module, with its own memory limits. `Snapshot::from_columns` makes one that no file
  holds.
- Checking an effect together with its children: `validate::validate_effect`.
- `Report::new_since` and `Problem::function`.
- Editing: `ParticleFile::new` and `rename_references`; inserting, copying, duplicating and moving functions; adding,
  inserting, removing and moving children; adding, inserting, moving and removing list items.
- Carrying a function or an object between files as a `Part`.
- Listing, renumbering and merging control points.
- `FloatSource::RopeSegment`: a particle's place in its rope as an input.
- The particle format `vpcf67` of game build 6965. `ParticleFile::upgrade` converts to it, and an upgraded file is
  written in it; a file that is not upgraded keeps its format.
- `validate::Rule::UnknownFormat`: the format is none the crate knows, so the game is newer than the crate.
- `Value` has the new variants `List`, `Object` and `Null`; `ValueError` and `Error` have new variants for the new
  refusals.

#### Changed

- **Breaking:** `TransformInput`, `Bias` and `Noise` are `#[non_exhaustive]`, so they can no longer be built with a
  struct literal or destructured without `..`. Use `TransformInput::control_point`, `Bias::new` or `Noise::new`, then
  set the other fields.
- `ObjectMut::set` and `ObjectMut::reset` refuse the function lists of a system (`ValueError::FunctionList`). Change
  them with the function methods; `reset` used to delete a list.
- `insert_function` refuses a CPU class in a GPU system.
- Inserting or removing a function keeps the initializer override of older behavior versions on the same functions.
- `set` and `set_color` keep the stored form of a value where it can hold the new one exactly.
- `C_OP_LightningSnapshotGenerator` has `m_PathParams` in place of `m_nCPStartPnt` and `m_nCPEndPnt`, and `m_bSaveOffset`.
- Fields that hold lists, objects or pointers read as values instead of failing.
- Recolouring is faster.

#### Fixed

- An embedded object that is not stored reads as its owner's default, where the owner has its own: the path of
  `C_OP_LightningSnapshotGenerator` ends at point 1. One stored without an end ends at 0.
- A transform input reads even when a field its type ignores holds something unreadable.
- An initializer carried as a `Part` out of a system of behavior version 5 or older that has no
  `m_nFirstMultipleOverride_BackwardCompat` stays one that the engine can skip.

### s2-particle-sim

New crate. It plays Source 2 particle systems (`vpcf_c`) on the CPU by the rules of the engine's particle module,
without drawing them: random draws, time steps, emitters and particle functions, children, control points, models and
hitboxes, snapshots and ground traces. It returns records of what to draw and names every class and value kind it
cannot run. It reads the random table from the caller's own `particles.dll` and ships none.

A sprite's map of normals is no layer of its colour: it comes apart from `SpriteSettings::textures`, as
`SpriteSettings::normal_map`.

What bends the picture behind it is passed on: `SpriteSettings::refraction` and `StripSettings::refraction` (`Refraction`)
have the fixed settings, `SpriteParams::refract_amount` the amount in each frame. Such a renderer is not `lit`.
A sprite with a map of normals has no `refraction`: the shader turns it off.

The vectors a sprite's picture moves by between two frames are passed on: `SpriteSettings::motion` (`MotionVectors`) has
the texture, `SpriteParams::motion_scale` the strength in each frame.

`SpriteSettings::outline` (`Outline`) and `SpriteSettings::soft_edges` (`SoftEdges`) pass on `m_bOutline` and `m_bDistanceAlpha`
with the fields that go with them.

What only the caller knows is asked for or can be given, and `Sim::remarks` names what is still missing:

- `Sim::step_with` asks where the models a system draws have their bones and attachments (`HeldPoint`, `HeldModel`).
- `Sim::set_model_sequences` gives the boxes of an animated model's sequences.
- `Sim::set_model_translucent` tells which of the models a system draws are translucent; those with sequences are drawn
  in their renderer's turn (`ModelBatch::in_turn`). `ModelSettings::interleaved` is only what the file asks for, also when
  `ModelSettings::apart` is set, and a model that fades gets no turn by it.
- `World::sequence_times` gives how long the sequences of a texture's sheet take; an empty list says it has none.
- `Sim::unnumbered_points` tells without playing where the game may leave particles off the model they are on
  (`Reason::Unnumbered`).
- `Sim::nested` gives control points and models to one system of an effect apart from the others.
- `Sim::change_snapshot` replaces the contents of a snapshot while the effect runs.
- `World::view`, `is_in_sight`, `visible_share`, `wind`, `wind_in_volumes` and `object_scale` answer what a few classes ask of
  the game. Without them the answers are those of the game outside its main world.

`DrawList` also has `statuses`, `shakes`, `beams` (lights along a run of particles) and `blobs` (liquids).

The traits of an effect tell a number of particles that a snapshot gives as one that varies (`Amount::Varies`), and
`Effect::needs` also lists a point that a system reads, when it answers an event of its parent's particles, before it
sets the point itself.

`Sim::sort_place` and `Sim::sort_distance` say where a whole effect stands among others when they are drawn far to near,
by `Definition::sort_bias` and `Definition::sort_point`.

### s2-texture

#### Changed

- **Breaking:** `FrameBlend` is `#[non_exhaustive]`, so it can no longer be built with a struct literal or
  destructured without `..`.
- `Texture::display_size` returns the fill size only when the stored size is the fill size padded to a power of two,
  and the stored size otherwise. Use `Texture::fill_size` for the entry as stored.

#### Removed

- **Breaking:** `Sequence::fps`. Read `Sequence::total_time`, which holds the same value.

### s2-vpk

#### Added

- `Layers::shared` stacks archives held in an `Arc`, so one open game archive can serve several `Layers`;
  `Layers::top_arc` and `Layers::base_arc` hand them out.

#### Fixed

- `Layers::opened_game` is true only for `pak01_dir.vpk` in `game/citadel`, not in any folder named `citadel`, and
  however the path is spelled.
