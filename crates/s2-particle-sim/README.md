# s2-particle-sim

Plays Source 2 particle systems (`vpcf_c`, read by `s2-particle`) by the rules of `particles.dll`, on the CPU, without drawing.

- `Program::build(&file)` compiles one system. It never fails because of a class or value kind it does not know:
  `program.report()` names each of them, per function, as `Implemented`, `Approximate` (runs, with the fields it ignores)
  or `Missing`, and `report().system` names what the system itself asks for and does not get (children, snapshot, fallback,
  pre-simulation). A missing function keeps its turn, so the ids, salts and random integers of the others stay in place.
- `Sim::new(program, tables, options)` runs it. `step(dt)` simulates one frame as the engine does: in steps of at most the
  system's maximum time step, at most ten of them, or one longer step when it has a minimum. The result depends on the
  frame length, as in the game; feed a fixed `dt` for a repeatable picture. `Sim` is `Clone`: a copy is a saved state.
- `draw(&mut list)` gives one `SpriteBatch` per renderer that draws: its values of this moment (`SpriteParams`,
  `TextureParams`) and one `SpriteRecord` per particle; `SpriteBatch::write` appends the records as 76 bytes each. What
  does not change over time (blend mode, textures, sorting, orientation) is in `program.renderers()`.
- `set_point(index, control_point)` places one of the 64 control points.

One system at a time: children are named in the report and are left to the caller. Classes so far: `C_OP_InstantaneousEmitter`,
`C_INIT_InitFloat`, `C_INIT_CreateWithinSphereTransform`, `C_INIT_RandomColor`, `C_OP_Decay`, `C_OP_BasicMovement`,
`C_OP_InterpolateRadius`, `C_OP_FadeOutSimple`, `C_OP_RenderSprites`. Value kinds: literals, even random draws, vectors of
three float inputs, control point transforms.

## The random table

Every draw in the engine is an entry of one table of 4096 floats in `particles.dll`. It is not part of this crate. Read the
user's own `game/bin/win64/particles.dll` and pass its bytes to `Tables::from_particles_dll`, which looks at the known
offset, checks the hash, and otherwise searches the file for the table's shape (each multiple of 1/4096 once).
`random_source()` tells the result:

| `Source` | Meaning |
|---|---|
| `Verified` | the table this crate was checked with |
| `NewBuild` | a table of the right shape that moved or changed: draws are the game's, the classes may have changed |
| `Substitute` | none found: this crate's own table with the same spread; the effect looks right, its draws are not the game's |

## Seeds and rounding

The engine seeds each effect from an address and the clock, so no play in the game can be repeated; `Seed` is explicit here.
`C_OP_InterpolateRadius` and `C_OP_FadeOutSimple` divide with the processor's approximate reciprocal in the game. The
default, `Reciprocal::Exact`, divides exactly and differs by less than 0.1 %. `Reciprocal::Approximate` computes the
instruction's result as one processor maker defines it, bit for bit, on every machine.

## Limits

`Options::limits` caps the particles of a system; more is an error from `Sim::new`. Non-finite numbers in a file read as 0.

## Adding a class

1. Write `src/ops/<list>/<class>.rs` with a `pub static CLASS: ClassDef`, importing only `s2_particle_sim::op::prelude`.
   Every stored field the builder does not read is reported by itself.
2. Test it alone: `S2_SIM_CLASS=<absolute path> cargo test -p s2-particle-sim --features one-class --test one_class`.
3. `cargo run -p s2-particle-sim --example gen-registry` rewrites `src/ops/mod.rs`.

## Checks against the game

- `cargo test -p s2-particle-sim --release --test game -- --ignored --nocapture`: the table, two effects worked by hand, and
  every effect of the game built and run for two seconds twice. `S2_PARTICLES_DLL` names another copy of the library.
- `cargo run -p s2-particle-sim --release --example coverage`: how many files and whole effects are covered, and what is
  missing most. With part of a name, what one file lacks.
