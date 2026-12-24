# s2-particle

Read and write Source 2 compiled particle systems (`vpcf_c`) exactly as the game ships them and as `particles.dll` reads them.

- Default: `ParticleFile` reads the container and the DATA block (KV3 v4 or v5) and writes them back byte for byte; `format()`
  names the particle format version from the DATA GUID (`vpcf1` to `vpcf66`; the engine asks for `vpcf66`); `system()` lists
  the seven function lists as class-plus-fields nodes, the children and every resource reference.
  - `upgrade()` runs the engine's format converters (`tier0.dll`, `vpcf61` to `vpcf66`, one step each) on the tree, as the
    game does on load, and marks it `vpcf66`; a format the engine cannot convert is an error. `convert::step` runs one step.
  - `write()` rebuilds what the compiler derives from DATA: RERL from the flagged references (added before RED2 when the
    first reference appears, dropped with the last) and, from `vpcf63` on, RED2's particle entries (`particle_maxcount`,
    group, sleep time, draw distance, features, and one `particle_operator` count per enabled function, as
    `resourcecompiler.dll` writes them; `particle_data` gives them). Neither block is read by the game; the toolkit's
    dependency gathering reads RERL. An unedited file still writes back byte for byte.
  - `ParticleFile::new()` makes an empty system in the current format with the current behavior version.
  - `rename_references()` gives resource references other names; RERL follows on `write()`.
- Feature `schema`: the engine's particle classes and enums as a generated table (`schema::schema()`): each class's base,
  list, declared fields with type and dump default, behavior-version gates; enums with values. On top of it, `typed`:
  - `Function::typed()` / `System::typed()` give an `ObjectRef` with schema-checked `field`, `get` (stored) and
    `effective` (stored, or the default the engine reads for an absent field, or `Unknown`), `object`/`objects` for
    embedded classes, lists and input tables. The typed view reads values as the engine does only for a tree in the
    current format, so it refuses an older file (`ValueError::NotCurrent`): upgrade it first.
  - `Value` reads every shared type as the engine does: numbers, enums (name, decimal string or number), vectors,
    colours (3 or 4; three equal the same colour with alpha 255), strings, resources (flag required), float inputs (bare
    literal or table: every source and map type the game's files use, with the fields it reads), vector inputs (bare
    `[x, y, z]`, the two colour names, or a table of any type the files use), transform inputs (a bare number is a control
    point clamped to 0..=63 after `(int)`), model inputs, curves and gradients; `Value::to_node` writes it back in the form
    already stored. Types only the schema has read as `Other` with their name. Nothing is evaluated.
    Lists are `Value::List` and embedded classes `Value::Object`: an `ObjectValue` holds the fields one stores (a texture
    layer, for example) and is changed with `set` and `reset`. `ObjectRef::to_value()` gives a whole function as one.
  - `ParticleFile::function_mut`, `definition_mut`, `insert_function`, `remove_function` edit through `ObjectMut`. Every
    write the engine would refuse or misread is an error: unknown class, class of another list or dropped by the
    behavior version, unknown field, wrong type, unknown enum value, unflagged resource, out-of-range integer, string
    too long for `char[N]`, nesting past 64, a file not in the current format. Setting a value the field already reads
    as changes nothing. `ObjectMut::remove_unknown` removes a stale key the engine never reads.
  - Changes to the tree: `copy_function` (from another file, whichever KV3 version each has), `duplicate_function`,
    `move_function`; `add_child`, `insert_child`, `move_child`, `remove_child`, `child_mut`; and on an object `add_item`,
    `insert_item`, `move_item`, `remove_item` for the objects of a list field. A `Part` is a function, child or list
    object on its own, as stored, and `Part::to_bytes` keeps one outside a file. A `Part` is refused, and
    nothing changes, when the engine would drop it, when it holds a value the engine refuses or misreads or no file can
    hold, when it is of another class than the list, and when the engine makes something else of it in the behavior version
    of the system it goes into (`ValueError::VersionMeaning`; the engine has no conversion between those). Keys the engine
    never reads go in as they are. A function list is never set or reset as a whole.
  - Below behavior version 6 the engine skips the initializers before `m_nFirstMultipleOverride_BackwardCompat` when they
    set nothing new. That position stays between the same functions; only a function moved past another there changes
    sides. The opposite change brings it back to where it was, as long as the file is not written and read in between
    (a `Part` keeps its side, a moved function does not).
  - `System::points()` lists every control point the system names (fields, inputs, lists, defaults of absent fields), and
    `ParticleFile::renumber_points` gives them other numbers at once, or names the uses that cannot follow and changes
    nothing. It refuses to make two points in use one; `merge_points` does.
  - Defaults come from the dump, from the type's own default in classes the dump instantiated, and from the engine's
    constructors (`DefaultSource`): the function base, and every resource handle (six named defaults, such as the base
    sprite texture, the rest null); renderer base fields differ per renderer class and stay unknown.
  - `System::colors()` lists every colour a system draws with (colour fields, literal colour inputs and gradient stops
    as 0-255; colour scales and the vectors functions write into the tint attribute as 0-1), and
    `ParticleFile::set_color` sets one in its stored form.
- `validate::validate` (feature `schema`) reports, for a modder, what the engine does with a file (converting an older one
  first): errors for what fails the whole file (unknown or abstract class, unflagged resource, no format conversion,
  nesting past 64) or drops or misreads part of it (class in the wrong list, behavior-version gates, non-GPU functions in a
  GPU system, control points past 63, values of the wrong shape or enum names it does not know, references the caller's
  resolver does not find), warnings for stale keys, disabled functions and negative control points.
  `Report::new_since` gives the problems an earlier report did not have, and `Problem::function` the function one is in.
- `validate::validate_effect` (feature `schema`) checks a file with everything it starts: files that are missing or cannot be
  read, files that start themselves (the engine crashes on one that is its own child), chains past 64, and functions that
  steer a group no child is in, or one with more children than they reach. `EffectReport` also has the number of systems, the
  depth, the functions that steer each group and a free group number. Gate:
  `cargo test -p s2-particle --all-features --release --test effect_check -- --ignored --nocapture`.

## Snapshots

`snapshot::Snapshot::read` reads a particle snapshot (`vsnap_c`): the particle count, the attributes by name and type, the bone
names, and the `SNAP` block unpacked. `column` gives an attribute as `particles.dll` holds it, by attribute number
(`attribute_number` maps a name): names matched without case, int and float arrays converted to what the column holds, bone
columns from `skinning`, or from `hitbox` when there is none. Where the engine writes nothing into a column, its storage
is uncleared memory and the zeros the reader gives are a stand-in. `float`, `vector`, `int` and `bones` look up one value, the index
wrapped at the count. `read_with` takes `Limits`: one heap budget for everything the file makes the reader hold (64 MiB by
default). There is no writer. Gate: `cargo test -p s2-particle --release --test snapshot -- --ignored --nocapture`.

## Changes that break callers

Since the typed inputs came to cover every kind the game's files use:

- `FloatMap::Curve` has the fields `curve` and `mode` instead of the curve alone.
- `TransformInput` has three more fields (`range_max`, `growth_time`, `name`) and is no longer `Copy`.
- `TransformInput`, `Bias` and `Noise` can no longer be written as struct literals outside the crate: start from
  `TransformInput::control_point`, `Bias::new` or `Noise::new` and set the fields.

## Keeping the schema current

The table in `src/schema/table.rs` is generated from a schema dump of the game (one dump per game
update, a directory holding `game/citadel/steam.inf` and `DumpSource2/schemas`); it holds only names, types and numbers. After a game update:

1. Get the schema dump made from the new game build.
2. `cargo run -p s2-particle --example gen-schema -- <schema dump dir>` rewrites `src/schema/table.rs` (the build number comes from
   the dump's `game/citadel/steam.inf`).
3. Check the table against the installed game: `cargo test -p s2-particle --features schema --release --test drift -- --ignored`
   (the installed build is the one the table was last checked on, every class, field and enum value name is a string in
   `particles.dll`, the DLL's `C_OP_`/`C_INIT_` names equal the table's and its other `m_` names did not change, `tier0.dll`
   names no format newer than `vpcf66`, `particles.dll` asks for `vpcf66`), and against the game's files:
   `cargo test -p s2-particle --all-features --release --test corpus --test convert --test validate -- --ignored` (every
   class and field the game uses is in the table, apart from a short list of stale keys the engine ignores; every file
   converts, reads, writes back and validates without an error).
4. When everything passes, move `schema::VERIFIED_GAME_BUILD` to the new build.

A drift failure means the dump is older or newer than the installed game, or the engine added a format version that needs
a converter.
