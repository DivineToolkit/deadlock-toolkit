# s2-particle-sim

Plays Source 2 particle systems (`vpcf_c`, read by `s2-particle`) by the rules of `particles.dll`, on the CPU, without drawing.

- `Program::build(&file)` compiles one system. It never fails because of a class or value kind it does not know:
  `program.report()` names each of them, per function, as `Implemented`, `Approximate` (runs, with the fields it ignores)
  or `Missing`, and `report().system` names what the system itself asks for and does not get (children, snapshot,
  fallback).
- What a missing function leaves out changes the others. It keeps its turn for the salts, for the ids that are filled in
  before an initializer with a random input, and for the random integers of its stored constant inputs; adding its class
  later does not move those. It does not advance the query counter, which later varying inputs and initializers draw from,
  and its particles, ids, kills, written attributes and control points are absent. So draws are the game's only when
  `missing()` is empty; `is_exact()` is false otherwise.
- `Sim::new(program, tables, options)` runs it. `step(dt)` simulates one frame as the engine does: in steps of at most the
  system's maximum time step, at most ten of them, or one longer step when it has a minimum. The result depends on the
  frame length, as in the game; feed a fixed `dt` for a repeatable picture. `Sim` is `Clone`: a copy is a saved state.
- `Effect::load(name, |name| .., limits)` compiles an effect with everything it starts, and `effect.play(tables, options)` is
  the `Sim` of all of it; see below.
- `draw(&mut list)` gives one `SpriteBatch` per renderer that draws: its values of this moment (`SpriteParams`,
  `TextureParams`) and one `SpriteRecord` per particle; `SpriteBatch::write` appends the records as 76 bytes each. What
  does not change over time (blend mode, textures, sorting, orientation) is in `program.renderers()`. Ropes and trails give
  a `StripBatch` in `list.strips`, one `StripRecord` per segment (148 bytes). The docs of `StripRecord` and `StripSettings`
  say how the engine's shader draws them. `list.models`, `list.projected`, `list.lights` and `list.omni` are for the
  renderers of models, of materials laid on surfaces and of lights, with records of their own. `list.cables` has round tubes
  in the records of strips; the docs of `CableBatch` and `CableSettings` say how they differ.
- `list.beams` has lights that lie along a run of particles, `list.blobs` what a liquid is made of: the places and sizes, and in
  the docs of `BlobBatch` the formula of its surface. `list.statuses` and `list.shakes` are for the caller's own materials and camera.
- A texture's numbers can have a factor for each particle, and its alpha a cut that differs by particle. The settings of
  sprites and strips carry both (`SpriteTexture::factors`, `alpha_reference`); the shader works them out from the record, and
  the docs of `Factor` and `AlphaReference` say how.
- A renderer with `m_bRefract` shows the picture behind it, bent: `refraction` in the settings of sprites and strips, and
  `SpriteParams::refract_amount` in each frame; the docs of `Refraction` say how.
- An effect with `m_flPreSimulationTime` is at that time after its first `step`, whatever its length; that step takes longer.
- `set_point(index, control_point)` places one of the 64 control points.
- `stop(Stop { .. })` ends the emission, as the game does when an effect is over. With `play_endcap` the system plays its
  ending: functions marked for the endcap run, those marked for before it do not. Keep stepping until `is_finished()`;
  `restart()` plays the effect again from 0. An effect without anything that kills its particles never finishes.

## The bytes of sprites and strips

`write` gives little-endian 32-bit floats, except where bytes are named. Both start with random 0, extra1 4, age 8, extra2 12,
sequence 16, sequence1 20.

| Sprite, 76 bytes | at | Rope or trail segment, 148 bytes | at |
|---|---|---|---|
| zero | 24, 28 | v at its start, zero | 24, 28 |
| colour, 4 bytes | 32 | colour at its start, 4 bytes | 32 |
| position | 36 | four points: position and half width | 36, 52, 68, 84 |
| roll, yaw, pitch | 48 | v at its end | 100 |
| radius | 60 | roll, yaw, pitch | 104 |
| normal | 64 | colour at its end, 4 bytes | 116 |
| | | crop across and along, upright across and along, 4 bytes | 120 |
| | | normals at both ends | 124, 136 |

Colours are sRGB red, green, blue and linear alpha. A segment goes from its second to its third point. A cable's records are
segments with zeros for what it does not use; after them come its floats and then its vectors, one for each name in the settings.

## The bytes of models, projections and lights

Little-endian floats, except where whole numbers or bytes are named. A matrix is 12 floats by rows, from the thing's own space to the
world; the last of each row moves it.

| Model, 80 bytes | at | Projection, 64 bytes | at | Light, 52 bytes | at |
|---|---|---|---|---|---|
| matrix | 0 | matrix | 0 | position | 0 |
| colour, 4 bytes | 48 | colour, 4 bytes | 48 | range | 12 |
| model, whole | 52 | material, whole | 52 | colour, linear, with the intensity | 16 |
| skin, whole | 56 | sequence | 56 | spot direction or capsule end | 28 |
| sequence, whole | 60 | sequence of the second texture | 60 | colour at the capsule's end | 40 |
| time, rate | 64, 68 | | | | |
| meshes, 2 whole | 72 | | | | |

An omni light has 56 bytes: position 0, range 12, linear colour 16, direction 28, start of the fade 40, radius of the sphere 44, inner and
outer half angle 48. `LightRecord` lights fade as `Falloff` says; what a surface gets of an omni light at the distance d is

    color / max(1, d²) * smoothstep((range - d) / (range - fade)) * clamp((cos a - cos outer) / (cos inner - cos outer), 0, 1)

with distances in units and `a` the angle off the direction. The 1 is in units too, so the light grows until it is one unit away. The
engine multiplies this by the surface's colour and the cosine to its normal, and does not divide by π. At 180 and 180 leave the cone out.

- After the records of a model or projection batch come its variables, for each record 4 floats per name in the settings.
- `model` is a position in `ModelSettings::models`, or -1 for the model that stands at the control point `ModelSettings::point`.
- With `ModelSettings::center`, move the middle of the model's box to its origin before the matrix. The simulation reads no models.
- `time * rate / frames of the sequence` is how much of the sequence has played: its fraction when it loops, otherwise at most 1.
- `Meshes` says how the two last numbers pick parts of the model, `Falloff` how a light fades.
- A projection is a cube of side 1 about the origin, and the matrix makes it the box whose surfaces get the material.

## Control points and parts of an effect

`FunctionReport::points` lists the control points a function reads and sets, with the field, the component when it is only
one, and what the point stands for (`PointKind`: a position, a direction, a colour, a plain value). It follows the engine's
own report of them. `SystemReport::points()` goes over the system's and those of the functions that are on.

`effect.start(None)` gives the points a player without the game starts with, from the file's `preview` configuration, or the
one that is named: where each stands, the place it belongs to (`Anchor`: the scene, a model, one of its attachments, the
camera) and whether the file says so (`Origin::File`), a rule does (`Default`) or nothing (`Unknown`). A point that
is a value and not a place says `is_value()`.

`Program::build_without(&file, &off)` and `Effect::load_without(name, load, limits, &off)` turn functions off, by list and
position, in an effect also by system. The rest plays as the game plays it without them, with its other random numbers.

## What an effect is made of

`Traits::read(&file)` says what one system does without playing it: how many particles it can have, when and how many each
emitter gives, how long they live, where they are born, what each renderer draws and with which resources, what is given to
new particles and what changes later, and what ties it to its place: functions that read the particles of the parent, that
need a model, or that set control points in the systems above. Amounts are a number, a range, or `Varies`.

`effect.needs()` lists the control points an effect takes from outside: those it reads and does not surely set before, with
each use. `is_open()` says that nothing in the effect ever sets it, `is_value()` that it stands for numbers and not a place.
A point that is not listed can hold anything. `effect.given(system, group)` is the other side: the points a new child there
would find set, by whom, and whether from the first frame on. Gate over the installed game's effects:
`cargo test -p s2-particle-sim --release --test traits -- --ignored --nocapture`.

## Children

`Effect::load` asks its closure for each file once, by the name the parent gives it. `systems()` lists the systems, the effect
first and each child after its parent, with name, program, delay and place; `missing()` names the files the closure did not
have. A file's reference replacement or fallback plays in its place where the engine would pick it. `EffectLimits` ends
effects that start themselves.

The `Sim` steps, stops, restarts and finishes as a whole, and `set_point` reaches every system, as in the game. A child starts
after its delay, or with a stop that plays the endcap when it is only for that. It reads the parent's particles as they are
after the parent's frame, and emitters that answer to a birth or death emit in the middle of it. `sim.systems()` gives the
systems in the order of `effect.systems()`; `draw` and `count` are of one system, so a picture is all of their batches and
each can be hidden or shown alone.

The engine draws a system before its children, and those in the file's order, each with its own children right after it:
the order of `systems()`. Inside a system it goes by renderer. One thing can differ in the game: sprites and trails of a
system that has one such renderer, or only ones that add, may be set aside and drawn after all else of the effect, those of
the topmost systems first; whether the main view does that is not known. Whole effects are drawn far to near:
the one with the greatest `sim.sort_distance(eye)` first, by `sort_place()`, the middle of what it shows or a control point.

`effect.child_points()` lists the control points a system sets for one child and not for itself. A point a system sets for
itself reaches everything below it.

`Sim::new` plays one system without its children, which its report names.

## The world around an effect

Some classes draw lines through the world: to put particles on the ground, to stop them at a wall. `sim.set_world(world)`
gives the simulation, with all its children, something to meet. The one function a `World` must have is
`trace(&Ray) -> Option<Hit>`; `None` is a miss. A `Ray` carries what the engine asks with: its mask, the collision group, which objects count, and the
control point whose object the line goes through. Fill in both the fraction and the position of a `Hit`, as classes differ in
which one they use.

- `world::FlatGround { z }` is endless flat ground. Without a call the simulation has it at 0, as the game itself has for
  every effect outside its main world. An effect made to play above the ground needs its control points above 0.
- `world::Empty` has nothing. A miss is not the same as standing still: by default the classes take the end of the line for
  the ground, so particles fall by the whole length of it, some of them again in every step.

The other functions of `World` have the answers the game gives outside its main world, and few effects ask for them: `view`
is the camera, which some sprites and screen classes go by, `is_in_sight` and `visible_share` what of the effect can be seen,
`wind` and `wind_in_volumes` the wind, `object_scale` the size of what stands at a control point.

`src/ops/mod.rs` lists the classes there are so far; `coverage` below tells which are missing most.

## Models

Hero effects put particles on the hitboxes or bones of a model and carry them along. The simulation reads no models; it takes
what it needs as plain data:

- `sim.set_model(point, Some(model))` says what stands at a control point. A `ModelShape` has the bones, each with its place in
  the unmoved model, and the hitbox sets. Give it for every control point the effect takes from the hero, as each class names
  its own. `tests/hero_model.rs` makes one from a `.vmdl_c`, and a pose from a clip.
- `effect.with_snapshots(load)` reads the snapshots its files name, with `s2_particle::snapshot`, and binds each where its file
  says when the effect plays. `sim.set_snapshot(point, Some(snapshot))` binds one by hand. What emits by a snapshot emits
  nothing without it. `sim.change_snapshot(point, contents)` is for one the game writes anew while the effect runs, which an
  emitter can heed.
- `sim.set_pose(point, pose)` says where that model and its bones are, in the space of the control points. Call it before a
  `step`, as often as the model moves; `Pose::rest` is the model as it was built. A pose moves no control point: set those at
  attachments from the same pose.
- `sim.set_light_style(name, style)` gives one of the game's light styles, by which an omni light flickers. A light that names one says
  so in its settings, and without it shines evenly.
- `sim.set_model_box(name, corners)` says how large a model is that the effect draws itself. Only a few effects need it, those
  that ask for the middle of all they show; `sim.remarks()` then has `Reason::ModelBox` until it is given. An animated model
  is as large as the sequence it plays: `sim.set_model_sequences(name, sequences)` gives theirs.
- `sim.set_model_translucent(name, true)` says that the game counts such a model as translucent. With the sequences it decides
  whether the model is drawn in its renderer's turn among the others, `ModelBatch::in_turn`, or by the scene.

The model and its pose reach the children, and a `clone` of the simulation keeps them. All steps one frame is split into see the same pose. Hitboxes
are remembered from one time to the next, and what is carried along moves by the difference, so a model that jumps between two
frames takes its particles with it.

Without a call the classes get what the game answers for a point without an object: one box of 16 units round the control point
for the bones, one of no size at the origin of the world for the hitboxes. Two answers are not the game's: a model without a
pose stands unmoved at its control point, and a model without hitboxes or `Pose::bounds` has the box round all of its sets.

On such a box, and on that of a point without a model, the game leaves the number of the hitbox unset: whether particles then
follow the model hangs on what its memory held before. Here they do, and once one was made that way and something reads the
number, `sim.remarks()` has `Reason::Unnumbered` and `sim.is_exact()` is false. `sim.unnumbered_points()` tells without playing at
which control points that can happen with the models as they are: ask each of `sim.systems()` once the models are set.

`C_OP_SetControlPointsToModelParticles` puts control points on the models the system draws itself, one for each particle, for
its children to go on with. Only who draws those models knows where their bones and attachments are, so step such an effect
with `sim.step_with(dt, &mut |held| ...)`. It asks after every step, before the children take theirs, for the model at each of the
points, and `held` has the record the renderer would draw: answer with a `HeldModel`, its shape and pose and, when
`held.attachment` names one, where that attachment is. A point that got no answer stays at its particle, without a model, and
`sim.remarks()` has `Reason::DrawnModel`; so it is with a plain `step`.

`C_INIT_RandomNamedModelSequence` asks `World::sequences` for the names of a model's sequences; without an answer every name
counts as one the model does not have, which is -1.

`C_INIT_SequenceLifeTime` asks `World::sequence_times` how long the sequences of a texture's sheet take, for the textures in
`Definition::sheet_textures` until one has a sheet; answer with an empty list for one that has none. Without an answer it
leaves the lifetimes as they are, and `sim.remarks()` has `Reason::SheetTimes`.

## Inputs

Every float source and map, vector kind and gradient the game's files use is evaluated; `coverage::VALUE_KINDS` lists
them. A few follow a rule that is not proven; the report then says `UnprovenInput`: the invalid type (0), a control
point's fourth component, and rope segments. A transform from a range of control points picks one at every use, for
the class whose files have one (`AnyTransform`); the others report it. No name has a transform here, only the empty one.

## The engine's tables

Nearly every draw in the engine is an entry of one table of 4096 floats in `particles.dll` (the exception is the second
generator, see below), and one of its noise functions reads
256 vectors and three orders of 256 numbers there. They are not part of this crate. Read the user's own
`game/bin/win64/particles.dll` and pass its bytes to `Tables::from_particles_dll`, which searches the file for their shapes
and checks the hashes; a file without them is an error. `random_source()` and `noise_source()` tell what was found:

| `Source` | Meaning |
|---|---|
| `Verified` | the table this crate was checked with |
| `NewBuild` | a table of the right shape with other numbers: they are the game's, the classes may have changed |
| `Substitute` | you chose `Tables::substitute()`: this crate's own numbers with the same spread. The effect looks right, but `Sim::is_exact()` is false |

## Seeds and rounding

`Seed` picks one of the engine's two ways to create particles:

- `Seed::Unseeded(number)`, the default, is how the game plays effects. The engine seeds each from its memory address and the
  clock, for which `number` stands, so the same number gives the same run. An initializer takes a batch of 16 or more new
  particles in groups of four, where many classes draw other numbers.
- `Seed::Explicit(seed)` is how the engine runs a system that was created with a seed: one particle at a time.

In groups, `C_INIT_RandomColor` and `C_INIT_CreateWithinSphereTransform` draw from a second generator.
`C_OP_PositionLock` draws from it every step the times it lets go at. The engine keeps it per thread for all effects
together. Its rule and its start are the engine's; how far it has got when an effect begins depends on everything the
thread played before, so here each system has its own, started from the number of its seed.

Many classes divide by a lifetime or make a vector unit length with the processor's approximate instructions. The
default, `Reciprocal::Exact`, computes the true value and differs by less than 0.1 %. `Reciprocal::Approximate` computes
what the instructions give on one maker's processors, bit for bit, on every machine.

## Limits

`Options::light` is the light of the scene, one colour everywhere, which `C_INIT_RandomColor` can mix in.
`Options::world_time` is the machine's clock when the effect is made, which 26 effects move their noise by.
`Options::limits` caps the particles of a system; more is an error from `Sim::new`. Non-finite numbers in a file read as 0.

The records are not filtered. A world, model, snapshot, control point or file with extreme numbers can still lead to NaN or
infinity in them, as it does in the engine; check what comes from strangers before it goes to a graphics card.

## Adding a class

1. Write `src/ops/<list>/<class>.rs` with a `pub static CLASS: ClassDef`, importing only `s2_particle_sim::op::prelude`.
   Every stored field the builder does not read is reported by itself. Read an input by its field
   (`b.float_input_or("m_flRadius", 5.0)?`) and evaluate it with the `cx` the function gets: `v.collection(cx)` once for
   the system, or `v.reader(cx)` before the loop and `.at(cx, i)` in it. Whether it is a number, a draw, a curve or the
   particle's age is not the class's business. Make the readers in the order the engine sets its inputs up: that is when
   numbers are evaluated, for the particles the function was called for. An initializer that passes the engine a first
   particle of 0 instead of its own uses `v.reader_from_zero(cx)`. One with its own code in slot 35 also states that form,
   in `run_groups`; compare the draws, the readers and the rounding, as they often differ from slot 34 (`run`). One that
   answers yes in slot 23 returns true from `stays_whole`. A constraint (`Constraint`) says in `enforce` whether it moved
   anything; the operator that moves the particles runs all of them until none does.
   `cx.points.moved(i)` is a point's way since the last frame, which every class turns into a speed by its own division. An operator whose loop counts blocks of four (the system's +0x78)
   goes over `cx.particles.lanes()`, one that counts particles (+0x74) over `len()`: what is left in the places after the
   last particle is where a new one starts. `Access` states the class's masks: slot 30 is `writes`, 31 `reads`, 32 `initial`
   and 33 `live`. An emitter also states what a start (slot 35) and a stop
   (slot 36) do to its state, and when it is finished; both are called whatever its endcap state is.
2. Test it alone: `S2_SIM_CLASS=<absolute path> cargo test -p s2-particle-sim --features one-class --test one_class`.
   A class that needs the parent's particles or points finds them in `cx.parent()`, which is `None` in a system that plays
   alone. One that reads the parent's ids says so in `Access::parent_ids`. An emitter that answers events names them in
   `events`, and then finds the particles in `cx.event()`; it says with `set_per_event` how many it makes for each. The
   children are `cx.children()`, with `Sim::group` to pick by, and `place_child_point`, `put_child_to_sleep`, `wake_child`,
   `restart_child` and `stop_child` to act on them. A class that culls or raises
   events of users calls `cx.raise` besides `cx.kill`.
   A renderer names its `Batch`, the kind of thing it draws; what it keeps from frame to frame changes in `remember`, not in `draw`.
   An emitter says in `skipped` what it does when the effect starts ahead of time.
3. `cargo run -p s2-particle-sim --example gen-registry` rewrites `src/ops/mod.rs`.

## Checks against the game

- `cargo test -p s2-particle-sim --release --test game -- --ignored --nocapture`: the tables, two effects worked by hand, every
  input of every effect evaluated at four ages, every effect built and run for two seconds
  twice, without and with a seed, every effect stopped after 60 frames and played to its end, and every effect with
  children played whole. `S2_PARTICLES_DLL` names another copy of the library.
- For comparison tools: `cargo run -p s2-particle-sim --release --example dump -- <file.vpcf_c> <particles.dll> [seed]
  [--explicit] [--approximate] [--lanes]` plays one system by the commands it reads from stdin, one per line
  (`point <index> <x y z> [<forward> <left> <up>]`, `step <seconds>`, `stop`), and prints one line of JSON after each step:
  `count`, `clocks` (the times, the counters of ids and draws, the seed and the salt), and for each stored attribute by its
  engine name the values now (`attributes`) and at creation (`initial`). Every number reads back to the same bits. Compare
  with exact reciprocals; `--lanes` adds the places after the last particle.
- `cargo run -p s2-particle-sim --release --example coverage`: how many files and whole effects are covered, and what is
  missing most. With part of a name, what one file lacks.
