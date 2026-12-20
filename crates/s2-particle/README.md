# s2-particle

Read and write Source 2 compiled particle systems (`vpcf_c`) exactly as the game ships them and as `particles.dll` reads them.

- Default: `ParticleFile` reads the container and the DATA block (KV3 v4 or v5) and writes them back byte for byte; `format()`
  names the particle format version from the DATA GUID (`vpcf1` to `vpcf66`; the engine asks for `vpcf66` and converts older
  ones on load); `system()` lists the seven function lists as class-plus-fields nodes, the children and every resource reference.
- Feature `schema`: the engine's particle classes and enums as a generated table (`schema::schema()`): each class's base,
  list, declared fields with type and dump default, behavior-version gates; enums with values.

## Keeping the schema current

The table in `src/schema/table.rs` is generated from the schema dump of a GameTracking-Deadlock clone (one dump per game
update); it holds only names, types and numbers. After a game update:

1. Update the clone (`git pull` in it).
2. `cargo run -p s2-particle --example gen-schema -- <clone dir>` rewrites `src/schema/table.rs` (the build number comes from
   the clone's `game/citadel/steam.inf`).
3. Check the table against the installed game: `cargo test -p s2-particle --features schema --release --test drift -- --ignored`
   (every class, field and enum value name is a string in `particles.dll`, the DLL's `C_OP_`/`C_INIT_` names equal the
   table's, `tier0.dll` names no format newer than `vpcf66`, `particles.dll` asks for `vpcf66`), and against the game's files:
   `cargo test -p s2-particle --features schema --release --test corpus -- --ignored` (every class and field the game uses
   is in the table, apart from a short list of stale keys the engine ignores).

A drift failure means the dump is older or newer than the installed game, or the engine added a format version that needs
a converter.
